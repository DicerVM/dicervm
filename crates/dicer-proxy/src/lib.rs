//! The DicerVM egress proxy.
//!
//! Clients (VMs) authenticate with a token in `Proxy-Authorization`. Each
//! client has allow rules; a request goes upstream only when one matches.
//! HTTPS is intercepted with leaves issued by the host group CA so that
//! method and path can be checked and credentials injected; passthrough
//! rules splice TCP instead. State (clients, secrets, rules) is sealed on
//! disk and managed through an admin API on a Unix socket.

pub mod admin;
pub mod egress;
pub mod login;
pub mod netdev;
pub mod oauth;
pub mod rules;
pub mod seal;
pub mod secret;
pub mod server;
pub mod state;
pub mod tls;

use anyhow::Context;
use ipnet::IpNet;
use rustls::pki_types::CertificateDer;
use std::{
    net::{IpAddr, SocketAddr},
    os::unix::fs::PermissionsExt,
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub use state::Store;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Mode {
    /// Unknown CONNECT destinations are refused at once.
    #[default]
    Strict,
    /// Unknown HTTPS destinations are intercepted far enough to log the
    /// first request, which is then refused.
    Audit,
}

impl Mode {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Strict => "strict",
            Self::Audit => "audit",
        }
    }
}

impl std::str::FromStr for Mode {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        match s {
            "strict" => Ok(Self::Strict),
            "audit" => Ok(Self::Audit),
            _ => Err(format!("invalid mode {s:?}: use strict or audit")),
        }
    }
}

pub struct Config {
    /// Directory for state.json, proxy.crt/key and admin.sock.
    pub dir: PathBuf,
    /// Master key file for the sealed state.
    pub seal_key_file: PathBuf,
    /// Host group CA, PEM.
    pub ca_cert_pem: String,
    pub ca_key_pem: String,
    pub bind: IpAddr,
    /// 0 picks a free port (tests).
    pub http_port: u16,
    pub https_port: u16,
    /// Extra names for the listener certificate (the bind IP is always in).
    pub sans: Vec<String>,
    pub deny_cidrs: Vec<IpNet>,
    pub mode: Mode,
    /// Host group whose CA issued the proxy's certificates (reported by
    /// `GET /proxy/v1/info`).
    pub hostgroup: String,
    /// Trust exactly these roots upstream instead of the system store.
    pub upstream_roots: Option<Vec<CertificateDer<'static>>>,
}

impl Config {
    pub fn state_file(&self) -> PathBuf {
        self.dir.join("state.json")
    }
    pub fn admin_socket(&self) -> PathBuf {
        self.dir.join("admin.sock")
    }
}

/// A started proxy.
pub struct Running {
    pub http_addr: SocketAddr,
    pub https_addr: SocketAddr,
    pub admin_socket: PathBuf,
    pub store: Arc<Store>,
    stop: CancellationToken,
    tasks: Vec<JoinHandle<()>>,
}

impl Running {
    /// Stops accepting connections and removes the admin socket.
    pub async fn shutdown(self) {
        self.stop.cancel();
        for t in self.tasks {
            let _ = t.await;
        }
        let _ = std::fs::remove_file(&self.admin_socket);
    }

    pub fn stop_token(&self) -> CancellationToken {
        self.stop.clone()
    }
}

/// Opens the state, prepares certificates and starts the listeners and
/// the admin API.
pub async fn start(cfg: Config) -> anyhow::Result<Running> {
    state::create_private_dir(&cfg.dir)?;
    std::fs::set_permissions(&cfg.dir, std::fs::Permissions::from_mode(0o700))
        .with_context(|| format!("chmod {}", cfg.dir.display()))?;
    let state_file = cfg.state_file();
    // A new key is only made for new state: an existing state with a
    // missing key file must not be silently replaced.
    let master = seal::load_master_key(&cfg.seal_key_file, !state_file.exists())?;
    let store = Store::open(&state_file, &master)?;

    let ca = Arc::new(tls::Ca::from_pem(&cfg.ca_cert_pem, &cfg.ca_key_pem)?);
    let mut names = vec![];
    if !cfg.bind.is_unspecified() {
        names.push(cfg.bind.to_string());
    }
    for s in &cfg.sans {
        if !names.contains(s) {
            names.push(s.clone());
        }
    }
    if names.is_empty() {
        names.push("localhost".into());
    }
    let proxy_ck = tls::proxy_cert(&ca, &cfg.dir, &names)?;
    let acceptor = tokio_rustls::TlsAcceptor::from(tls::server_config(proxy_ck, true)?);
    let client_tls = tls::upstream_client_config(cfg.upstream_roots.as_deref())?;
    let shared = Arc::new(server::Shared::new(
        store.clone(),
        cfg.mode,
        egress::Egress::new(cfg.deny_cidrs.clone()),
        tls::LeafCache::new(ca),
        client_tls,
    ));

    let http = tokio::net::TcpListener::bind((cfg.bind, cfg.http_port))
        .await
        .with_context(|| format!("bind {}:{}", cfg.bind, cfg.http_port))?;
    let https = tokio::net::TcpListener::bind((cfg.bind, cfg.https_port))
        .await
        .with_context(|| format!("bind {}:{}", cfg.bind, cfg.https_port))?;
    let (http_addr, https_addr) = (http.local_addr()?, https.local_addr()?);

    let sock = cfg.admin_socket();
    let _ = std::fs::remove_file(&sock);
    let admin = tokio::net::UnixListener::bind(&sock)
        .with_context(|| format!("bind {}", sock.display()))?;
    std::fs::set_permissions(&sock, std::fs::Permissions::from_mode(0o600))?;

    let stop = CancellationToken::new();
    let mut tasks = vec![];
    tasks.push(tokio::spawn(server::serve_plain(
        shared.clone(),
        http,
        stop.clone(),
    )));
    tasks.push(tokio::spawn(server::serve_tls(
        shared.clone(),
        https,
        acceptor,
        stop.clone(),
    )));
    {
        let info = admin::ProxyInfo {
            bind: cfg.bind.to_string(),
            http_port: http_addr.port(),
            https_port: https_addr.port(),
            hostgroup: cfg.hostgroup.clone(),
            mode: cfg.mode.as_str().to_string(),
        };
        let (app, stop) = (admin::router(store.clone(), info), stop.clone());
        tasks.push(tokio::spawn(async move {
            if let Err(e) = axum::serve(admin, app)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await
            {
                tracing::error!("admin API: {e}");
            }
        }));
    }
    {
        let (store, stop) = (store.clone(), stop.clone());
        tasks.push(tokio::spawn(async move {
            loop {
                tokio::select! {
                    _ = stop.cancelled() => return,
                    _ = tokio::time::sleep(Duration::from_secs(10)) => {}
                }
                match store.prune_expired() {
                    Ok(0) => {}
                    Ok(n) => tracing::info!("removed {n} expired rule(s)"),
                    Err(e) => tracing::warn!("pruning expired rules: {e:#}"),
                }
            }
        }));
    }
    tracing::info!("mode {}", cfg.mode.as_str());
    tracing::info!("HTTP listening on {http_addr}");
    tracing::info!("HTTPS listening on {https_addr}");
    tracing::info!("admin API on unix:{}", sock.display());
    Ok(Running {
        http_addr,
        https_addr,
        admin_socket: sock,
        store,
        stop,
        tasks,
    })
}
