//! Connections through the DicerVM proxy: TLS to its HTTPS port, verified
//! against the guest's trust store, then `CONNECT host:port`.

use anyhow::{Context, bail};
use base64::Engine;
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use std::net::SocketAddr;
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{TcpSocket, TcpStream};
use tokio_rustls::{TlsConnector, client::TlsStream};

use super::config::ProxyConfig;

pub type ProxyStream = TlsStream<TcpStream>;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_RESPONSE_HEAD: usize = 16 * 1024;

/// The system trust store plus the PEM certificates in `extra` (if it
/// exists).
pub fn root_store(extra: &[&Path]) -> anyhow::Result<rustls::RootCertStore> {
    let mut roots = rustls::RootCertStore::empty();
    let native = rustls_native_certs::load_native_certs();
    for e in &native.errors {
        tracing::debug!("proxy: system trust store: {e}");
    }
    let (added, _) = roots.add_parsable_certificates(native.certs);
    let mut extra_added = 0;
    for path in extra {
        if !path.exists() {
            continue;
        }
        let certs: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(path)
            .with_context(|| format!("read {}", path.display()))?
            .filter_map(Result::ok)
            .collect();
        extra_added += roots.add_parsable_certificates(certs).0;
    }
    if added + extra_added == 0 {
        bail!("no trusted CA certificates found (system store and {extra:?})");
    }
    Ok(roots)
}

/// Uses the *ring* provider (deprecated for lacking post-quantum key
/// exchange), which, unlike aws-lc-rs, builds for musl without CMake.
#[allow(deprecated)]
pub fn client_config(roots: rustls::RootCertStore) -> Arc<rustls::ClientConfig> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let cfg = rustls::ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .expect("ring supports the default protocol versions")
        .with_root_certificates(roots)
        .with_no_client_auth();
    Arc::new(cfg)
}

/// How to reach the proxy.
#[derive(Clone)]
pub struct Upstream {
    pub addr: SocketAddr,
    server_name: ServerName<'static>,
    pub tls: Arc<rustls::ClientConfig>,
    auth: String,
    mark: Option<u32>,
}

impl Upstream {
    pub fn new(addr: SocketAddr, token: &str, tls: Arc<rustls::ClientConfig>) -> Self {
        let auth = base64::engine::general_purpose::STANDARD.encode(format!("proxy:{token}"));
        Self {
            addr,
            server_name: ServerName::IpAddress(addr.ip().into()),
            tls,
            auth,
            mark: None,
        }
    }

    /// From the helper config, trusting the system store and `ca_file`;
    /// sockets carry [`super::config::SOCKET_MARK`] when running as root.
    pub fn from_config(cfg: &ProxyConfig) -> anyhow::Result<Self> {
        let roots = root_store(&[&cfg.ca_file])?;
        let mut up = Self::new(cfg.https_addr(), &cfg.token, client_config(roots));
        if nix::unistd::Uid::effective().is_root() {
            up.mark = Some(super::config::SOCKET_MARK);
        }
        Ok(up)
    }

    async fn tcp(&self) -> anyhow::Result<TcpStream> {
        let sock = if self.addr.is_ipv4() {
            TcpSocket::new_v4()?
        } else {
            TcpSocket::new_v6()?
        };
        if let Some(mark) = self.mark {
            nix::sys::socket::setsockopt(&sock, nix::sys::socket::sockopt::Mark, &mark)
                .context("SO_MARK")?;
        }
        let s = sock
            .connect(self.addr)
            .await
            .with_context(|| format!("connect to proxy {}", self.addr))?;
        s.set_nodelay(true)?;
        Ok(s)
    }

    /// Opens a tunnel to `target` (`host:port`).
    pub async fn connect(&self, target: &str) -> anyhow::Result<ProxyStream> {
        tokio::time::timeout(CONNECT_TIMEOUT, self.connect_inner(target))
            .await
            .with_context(|| format!("CONNECT {target}: timed out"))?
    }

    async fn connect_inner(&self, target: &str) -> anyhow::Result<ProxyStream> {
        let tcp = self.tcp().await?;
        let mut s = TlsConnector::from(self.tls.clone())
            .connect(self.server_name.clone(), tcp)
            .await
            .with_context(|| format!("TLS handshake with proxy {}", self.addr))?;
        let req = format!(
            "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\nProxy-Authorization: Basic {}\r\n\r\n",
            self.auth
        );
        s.write_all(req.as_bytes()).await?;
        s.flush().await?;
        let head = read_head(&mut s).await?;
        let status = head.lines().next().unwrap_or("").trim().to_string();
        let code = status.split_whitespace().nth(1).unwrap_or("");
        if !code.starts_with('2') {
            bail!("CONNECT {target}: proxy answered {status:?}");
        }
        Ok(s)
    }
}

/// Reads an HTTP response head (up to and including the blank line) one
/// byte at a time, so nothing after it is consumed.
pub async fn read_head<S: AsyncRead + Unpin>(s: &mut S) -> anyhow::Result<String> {
    let mut head = Vec::with_capacity(128);
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") && !head.ends_with(b"\n\n") {
        if head.len() >= MAX_RESPONSE_HEAD {
            bail!("proxy response head too large");
        }
        if s.read(&mut b).await? == 0 {
            bail!("proxy closed the connection");
        }
        head.push(b[0]);
    }
    Ok(String::from_utf8_lossy(&head).into_owned())
}

/// Copies both ways until both sides are done; errors (resets) just end it.
pub async fn splice<A, B>(a: &mut A, b: &mut B)
where
    A: AsyncRead + AsyncWrite + Unpin,
    B: AsyncRead + AsyncWrite + Unpin,
{
    if let Err(e) = tokio::io::copy_bidirectional(a, b).await {
        tracing::debug!("proxy: splice ended: {e}");
    }
}
