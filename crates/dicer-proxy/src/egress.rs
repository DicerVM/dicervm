//! Upstream dialling: resolve once, check every address against the deny
//! list, then connect only to the addresses that were checked.

use hyper::Uri;
use hyper_util::rt::TokioIo;
use ipnet::IpNet;
use std::{
    future::Future,
    net::{IpAddr, SocketAddr},
    pin::Pin,
    sync::Arc,
    task::{Context, Poll},
    time::Duration,
};
use tokio::net::TcpStream;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// Ranges denied when a host group's proxy sets no `deny_cidrs`: this
/// network, loopback, link-local (cloud metadata), the private and
/// carrier-grade NAT ranges, multicast, and their IPv6 counterparts.
pub const DEFAULT_DENY: &[&str] = &[
    "0.0.0.0/8",
    "10.0.0.0/8",
    "100.64.0.0/10",
    "127.0.0.0/8",
    "169.254.0.0/16",
    "172.16.0.0/12",
    "192.168.0.0/16",
    "224.0.0.0/4",
    "::/128",
    "::1/128",
    "fc00::/7",
    "fe80::/10",
    "ff00::/8",
];

/// [`DEFAULT_DENY`] plus the subnets of the host's own addresses (which
/// may be public).
pub async fn default_deny() -> Vec<IpNet> {
    let mut out: Vec<IpNet> = DEFAULT_DENY
        .iter()
        .map(|s| s.parse().expect("valid default deny range"))
        .collect();
    match crate::netdev::local_subnets().await {
        Ok(nets) => {
            for n in nets {
                if !out.iter().any(|o| o.contains(&n)) {
                    out.push(n);
                }
            }
        }
        Err(e) => tracing::warn!("listing host addresses for the default deny list: {e:#}"),
    }
    out
}

#[derive(Debug, thiserror::Error)]
pub enum EgressError {
    #[error("{host} resolves to {ip}, which is in denied range {net}")]
    Denied {
        host: String,
        ip: IpAddr,
        net: IpNet,
    },
    #[error("resolve {host}: {err}")]
    Resolve { host: String, err: String },
    #[error("connect {host}:{port}: {err}")]
    Connect {
        host: String,
        port: u16,
        err: String,
    },
}

impl EgressError {
    /// Short reason for log lines.
    pub fn reason(&self) -> &'static str {
        match self {
            Self::Denied { .. } => "deny-cidr",
            Self::Resolve { .. } => "dns",
            Self::Connect { .. } => "connect",
        }
    }
}

#[derive(Debug, Clone, Default)]
pub struct Egress {
    deny: Arc<Vec<IpNet>>,
}

impl Egress {
    pub fn new(deny: Vec<IpNet>) -> Self {
        Self {
            deny: Arc::new(deny),
        }
    }

    fn denied(&self, ip: IpAddr) -> Option<IpNet> {
        let ip = match ip {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
            v4 => v4,
        };
        self.deny.iter().find(|n| n.contains(&ip)).copied()
    }

    /// Resolves `host` and checks every address. Any denied address fails
    /// the whole lookup.
    pub async fn resolve(&self, host: &str, port: u16) -> Result<Vec<SocketAddr>, EgressError> {
        let addrs: Vec<SocketAddr> = match host.parse::<IpAddr>() {
            Ok(ip) => vec![SocketAddr::new(ip, port)],
            Err(_) => tokio::net::lookup_host((host, port))
                .await
                .map_err(|e| EgressError::Resolve {
                    host: host.into(),
                    err: e.to_string(),
                })?
                .collect(),
        };
        if addrs.is_empty() {
            return Err(EgressError::Resolve {
                host: host.into(),
                err: "no addresses".into(),
            });
        }
        for a in &addrs {
            if let Some(net) = self.denied(a.ip()) {
                return Err(EgressError::Denied {
                    host: host.into(),
                    ip: a.ip(),
                    net,
                });
            }
        }
        Ok(addrs)
    }

    /// Connects to the first reachable address of a checked list.
    pub async fn connect_addrs(
        &self,
        host: &str,
        addrs: &[SocketAddr],
    ) -> Result<TcpStream, EgressError> {
        let mut last = String::from("no addresses");
        for a in addrs {
            match tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(a)).await {
                Ok(Ok(s)) => {
                    let _ = s.set_nodelay(true);
                    return Ok(s);
                }
                Ok(Err(e)) => last = format!("{a}: {e}"),
                Err(_) => last = format!("{a}: timed out"),
            }
        }
        Err(EgressError::Connect {
            host: host.into(),
            port: addrs.first().map(|a| a.port()).unwrap_or(0),
            err: last,
        })
    }

    pub async fn connect(&self, host: &str, port: u16) -> Result<TcpStream, EgressError> {
        let addrs = self.resolve(host, port).await?;
        self.connect_addrs(host, &addrs).await
    }
}

/// A hyper connector that dials through [`Egress`].
impl tower::Service<Uri> for Egress {
    type Response = TokioIo<TcpStream>;
    type Error = EgressError;
    type Future = Pin<Box<dyn Future<Output = Result<Self::Response, Self::Error>> + Send>>;

    fn poll_ready(&mut self, _: &mut Context<'_>) -> Poll<Result<(), Self::Error>> {
        Poll::Ready(Ok(()))
    }

    fn call(&mut self, uri: Uri) -> Self::Future {
        let me = self.clone();
        Box::pin(async move {
            let host = crate::rules::normalize_host(uri.host().unwrap_or_default());
            let port = uri
                .port_u16()
                .unwrap_or(if uri.scheme_str() == Some("https") {
                    443
                } else {
                    80
                });
            Ok(TokioIo::new(me.connect(&host, port).await?))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn deny_ranges() {
        let e = Egress::new(vec![
            "127.0.0.0/8".parse().unwrap(),
            "10.0.0.0/8".parse().unwrap(),
        ]);
        assert!(matches!(
            e.resolve("127.0.0.1", 80).await,
            Err(EgressError::Denied { .. })
        ));
        assert!(matches!(
            e.resolve("::ffff:10.1.2.3", 80).await,
            Err(EgressError::Denied { .. })
        ));
        assert!(matches!(
            e.resolve("localhost", 80).await,
            Err(EgressError::Denied { .. }) | Err(EgressError::Resolve { .. })
        ));
        assert!(e.resolve("192.0.2.1", 80).await.is_ok());
        assert!(Egress::default().resolve("127.0.0.1", 80).await.is_ok());
    }
}
