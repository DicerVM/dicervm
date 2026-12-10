//! The DicerVM egress proxy.
//!
//! Clients (VMs) authenticate with a token in `Proxy-Authorization`. Each
//! client has allow rules; a request goes upstream only when one matches.
//! HTTPS is intercepted with leaves issued by the host group CA so that
//! method and path can be checked and credentials injected; passthrough
//! rules splice TCP instead. State (clients, secrets, rules) is sealed on
//! disk and managed through the admin API ([`Proxy::admin_router`]).
//!
//! One [`Proxy`] holds the store and serves the listeners of any number of
//! host groups, each with its own CA, address, deny list and mode.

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

use anyhow::{Context, bail};
use ipnet::IpNet;
use rustls::pki_types::CertificateDer;
use std::{
    net::{IpAddr, SocketAddr},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    sync::{Arc, Mutex, RwLock},
    time::Duration,
};
use tokio::task::JoinHandle;
use tokio_util::sync::CancellationToken;

pub use admin::ProxyInfo;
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

/// Where the shared state lives.
pub struct StoreConfig {
    /// Directory for state.json and the listener certificates.
    pub dir: PathBuf,
    /// Master key file for the sealed state.
    pub seal_key_file: PathBuf,
    /// Trust exactly these roots upstream instead of the system store.
    pub upstream_roots: Option<Vec<CertificateDer<'static>>>,
}

/// One host group's pair of listeners.
pub struct ListenerConfig {
    /// Host group whose CA issues the listener's certificates.
    pub hostgroup: String,
    /// Host group CA, PEM.
    pub ca_cert_pem: String,
    pub ca_key_pem: String,
    pub bind: IpAddr,
    /// 0 picks a free port.
    pub http_port: u16,
    pub https_port: u16,
    /// Extra names for the listener certificate (the bind IP is always in).
    pub sans: Vec<String>,
    pub deny_cidrs: Vec<IpNet>,
    pub mode: Mode,
    /// Log every stage of each connection at info level.
    pub trace: bool,
}

/// A started pair of listeners.
#[derive(Debug, Clone)]
pub struct Listening {
    pub info: ProxyInfo,
    pub http_addr: SocketAddr,
    pub https_addr: SocketAddr,
}

/// The proxy: one sealed store, its admin API and the listeners of every
/// host group. Clones share it.
#[derive(Clone)]
pub struct Proxy {
    inner: Arc<Inner>,
}

struct Inner {
    dir: PathBuf,
    store: Arc<Store>,
    client_tls: rustls::ClientConfig,
    stop: CancellationToken,
    tasks: Mutex<Vec<JoinHandle<()>>>,
    listeners: RwLock<Vec<ProxyInfo>>,
}

impl axum::extract::FromRef<Proxy> for Arc<Store> {
    fn from_ref(p: &Proxy) -> Self {
        p.inner.store.clone()
    }
}

/// Host group names end up in file names.
fn valid_group(g: &str) -> bool {
    !g.is_empty() && g.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl Proxy {
    /// Opens (or creates) the sealed state in `cfg.dir` and starts pruning
    /// expired rules. No listener runs yet.
    pub async fn open(cfg: StoreConfig) -> anyhow::Result<Self> {
        state::create_private_dir(&cfg.dir)?;
        std::fs::set_permissions(&cfg.dir, std::fs::Permissions::from_mode(0o700))
            .with_context(|| format!("chmod {}", cfg.dir.display()))?;
        let state_file = cfg.dir.join("state.json");
        // A new key is only made for new state: an existing state with a
        // missing key file must not be silently replaced.
        let master = seal::load_master_key(&cfg.seal_key_file, !state_file.exists())?;
        let store = Store::open(&state_file, &master)?;
        let client_tls = tls::upstream_client_config(cfg.upstream_roots.as_deref())?;
        let stop = CancellationToken::new();
        let prune = {
            let (store, stop) = (store.clone(), stop.clone());
            tokio::spawn(async move {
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
            })
        };
        Ok(Self {
            inner: Arc::new(Inner {
                dir: cfg.dir,
                store,
                client_tls,
                stop,
                tasks: Mutex::new(vec![prune]),
                listeners: RwLock::default(),
            }),
        })
    }

    pub fn store(&self) -> &Arc<Store> {
        &self.inner.store
    }

    /// A host group's listener certificate and key files.
    pub fn cert_files(&self, hostgroup: &str) -> (PathBuf, PathBuf) {
        (
            self.inner.dir.join(format!("proxy-{hostgroup}.crt")),
            self.inner.dir.join(format!("proxy-{hostgroup}.key")),
        )
    }

    /// Starts a host group's HTTP and HTTPS listeners.
    pub async fn listen(&self, cfg: ListenerConfig) -> anyhow::Result<Listening> {
        let g = &cfg.hostgroup;
        if !valid_group(g) {
            bail!("invalid host group name {g:?}");
        }
        if self.listeners().iter().any(|l| l.hostgroup == *g) {
            bail!("host group {g} already has a proxy");
        }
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
        let (crt, key) = self.cert_files(g);
        let proxy_ck = tls::proxy_cert(&ca, &crt, &key, &names)?;
        let acceptor = tokio_rustls::TlsAcceptor::from(tls::server_config(proxy_ck, true)?);
        let shared = Arc::new(server::Shared::new(
            self.inner.store.clone(),
            cfg.mode,
            egress::Egress::new(cfg.deny_cidrs.clone()),
            tls::LeafCache::new(ca),
            self.inner.client_tls.clone(),
            cfg.trace,
        ));
        let http = tokio::net::TcpListener::bind((cfg.bind, cfg.http_port))
            .await
            .with_context(|| format!("bind {}:{}", cfg.bind, cfg.http_port))?;
        let https = tokio::net::TcpListener::bind((cfg.bind, cfg.https_port))
            .await
            .with_context(|| format!("bind {}:{}", cfg.bind, cfg.https_port))?;
        let (http_addr, https_addr) = (http.local_addr()?, https.local_addr()?);
        {
            let stop = &self.inner.stop;
            let mut tasks = self.inner.tasks.lock().unwrap();
            tasks.push(tokio::spawn(server::serve_plain(
                shared.clone(),
                http,
                stop.clone(),
            )));
            tasks.push(tokio::spawn(server::serve_tls(
                shared,
                https,
                acceptor,
                stop.clone(),
            )));
        }
        let info = ProxyInfo {
            bind: cfg.bind.to_string(),
            http_port: http_addr.port(),
            https_port: https_addr.port(),
            hostgroup: g.clone(),
            mode: cfg.mode.as_str().to_string(),
        };
        self.inner.listeners.write().unwrap().push(info.clone());
        tracing::info!(
            "proxy for host group {g}: HTTP on {http_addr}, HTTPS on {https_addr}, mode {}",
            cfg.mode.as_str()
        );
        Ok(Listening {
            info,
            http_addr,
            https_addr,
        })
    }

    /// Every listener pair, in the order they were started.
    pub fn listeners(&self) -> Vec<ProxyInfo> {
        self.inner.listeners.read().unwrap().clone()
    }

    /// The admin API, `/proxy/v1/*`.
    pub fn admin_router(&self) -> axum::Router {
        admin::router(self.clone())
    }

    /// Also serves the admin API on a Unix socket (mode 0600) until
    /// shutdown.
    pub fn serve_admin_socket(&self, sock: &Path) -> anyhow::Result<()> {
        let _ = std::fs::remove_file(sock);
        let l = tokio::net::UnixListener::bind(sock)
            .with_context(|| format!("bind {}", sock.display()))?;
        std::fs::set_permissions(sock, std::fs::Permissions::from_mode(0o600))?;
        let (app, stop) = (self.admin_router(), self.inner.stop.clone());
        self.inner
            .tasks
            .lock()
            .unwrap()
            .push(tokio::spawn(async move {
                if let Err(e) = axum::serve(l, app)
                    .with_graceful_shutdown(stop.cancelled_owned())
                    .await
                {
                    tracing::error!("proxy admin API: {e}");
                }
            }));
        Ok(())
    }

    /// Stops every listener and the background tasks.
    pub async fn shutdown(&self) {
        self.inner.stop.cancel();
        let tasks = std::mem::take(&mut *self.inner.tasks.lock().unwrap());
        for t in tasks {
            let _ = t.await;
        }
        self.inner.listeners.write().unwrap().clear();
    }
}
