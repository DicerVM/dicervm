//! The helper's configuration, `/etc/dicer-agent/proxy.json` (mode 0600: it
//! holds the proxy token).

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};

pub const CONFIG_PATH: &str = "/etc/dicer-agent/proxy.json";
pub const DEFAULT_PROXY_IP: IpAddr = IpAddr::V4(Ipv4Addr::new(192, 168, 222, 1));
pub const DEFAULT_HTTP_PORT: u16 = 3128;
pub const DEFAULT_HTTPS_PORT: u16 = 3129;
/// Where the nat OUTPUT rules redirect outbound TCP to.
pub const DEFAULT_REDIRECT_PORT: u16 = 15129;
pub const DEFAULT_DOH_URL: &str = "https://cloudflare-dns.com/dns-query";
pub const DEFAULT_CONTROL_SOCKET: &str = "/run/dicer-proxy-helper.sock";
pub const DEFAULT_CA_FILE: &str = "/runner/ca.crt";
/// Firewall mark on the helper's own sockets, so its traffic is never
/// redirected back to itself.
pub const SOCKET_MARK: u32 = 0xd1ce;

/// One local TCP tunnel: connections to `listen` are carried to `dest`
/// through the proxy with `CONNECT`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tunnel {
    pub name: String,
    pub listen: SocketAddr,
    /// `host:port`.
    pub dest: String,
}

/// What a file looked like before `install` changed it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "kind", content = "value")]
pub enum Saved {
    Absent,
    Content(String),
    Symlink(PathBuf),
}

/// Everything `uninstall` needs to put back.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Restore {
    /// `/etc/resolv.conf`, when the helper rewrote it.
    pub resolv_conf: Option<Saved>,
    /// A systemd-resolved drop-in was written (and resolved restarted).
    pub resolved_dropin: bool,
    /// The helper merged its settings into `/etc/docker/daemon.json`.
    pub docker_merged: bool,
    /// The `proxies` value it replaced, if there was one.
    pub docker_proxies: Option<serde_json::Value>,
    /// `/etc/docker/daemon.json` did not exist before.
    pub docker_created: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ProxyConfig {
    pub proxy_ip: IpAddr,
    pub token: String,
    pub http_port: u16,
    pub https_port: u16,
    /// Run the DNS stub and point the guest's resolver at it.
    pub dns: bool,
    pub dns_listen: SocketAddr,
    /// DNS-over-HTTPS endpoint the stub forwards to, through the proxy.
    pub doh_url: String,
    pub redirect_port: u16,
    /// Extra CA bundle trusted for the proxy's TLS port (besides the
    /// system store).
    pub ca_file: PathBuf,
    /// Unix socket for unprivileged `proxy connect`.
    pub control_socket: PathBuf,
    pub tunnels: Vec<Tunnel>,
    pub restore: Restore,
}

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            proxy_ip: DEFAULT_PROXY_IP,
            token: String::new(),
            http_port: DEFAULT_HTTP_PORT,
            https_port: DEFAULT_HTTPS_PORT,
            dns: true,
            dns_listen: SocketAddr::from(([127, 0, 0, 1], 53)),
            doh_url: DEFAULT_DOH_URL.into(),
            redirect_port: DEFAULT_REDIRECT_PORT,
            ca_file: DEFAULT_CA_FILE.into(),
            control_socket: DEFAULT_CONTROL_SOCKET.into(),
            tunnels: Vec::new(),
            restore: Restore::default(),
        }
    }
}

impl ProxyConfig {
    pub fn https_addr(&self) -> SocketAddr {
        SocketAddr::new(self.proxy_ip, self.https_port)
    }

    /// `http://proxy:<token>@<ip>:<http_port>`, for `HTTP(S)_PROXY`, apt and
    /// Docker.
    pub fn http_proxy_url(&self) -> String {
        format!(
            "http://proxy:{}@{}",
            self.token,
            SocketAddr::new(self.proxy_ip, self.http_port)
        )
    }

    pub fn load(path: &Path) -> anyhow::Result<Self> {
        let text = std::fs::read_to_string(path).with_context(|| {
            format!(
                "read {} (is the proxy helper installed? run `dicer-agent proxy install`)",
                path.display()
            )
        })?;
        serde_json::from_str(&text).with_context(|| format!("parse {}", path.display()))
    }

    /// Writes the config atomically with mode 0600.
    pub fn save(&self, path: &Path) -> anyhow::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
        }
        let mut text = serde_json::to_string_pretty(self)?;
        text.push('\n');
        crate::boot::write_atomic(path, text.as_bytes(), 0o600, None)
    }

    pub fn add_tunnel(&mut self, t: Tunnel) -> anyhow::Result<()> {
        if !valid_name(&t.name) {
            bail!(
                "invalid tunnel name {:?} (use letters, digits, '-', '_' and '.')",
                t.name
            );
        }
        split_host_port(&t.dest)?;
        if let Some(other) = self
            .tunnels
            .iter()
            .find(|o| o.name != t.name && o.listen == t.listen)
        {
            bail!("{} is already used by tunnel {:?}", t.listen, other.name);
        }
        match self.tunnels.iter_mut().find(|o| o.name == t.name) {
            Some(o) => *o = t,
            None => self.tunnels.push(t),
        }
        Ok(())
    }

    pub fn remove_tunnel(&mut self, name: &str) -> anyhow::Result<Tunnel> {
        let i = self
            .tunnels
            .iter()
            .position(|t| t.name == name)
            .ok_or_else(|| anyhow::anyhow!("no tunnel named {name:?}"))?;
        Ok(self.tunnels.remove(i))
    }
}

fn valid_name(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 64
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

/// A hostname or IP literal safe to put in a `CONNECT` line.
pub fn valid_host(h: &str) -> bool {
    !h.is_empty()
        && h.len() <= 253
        && h.chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | ':' | '[' | ']'))
}

/// Splits `host:port` (`[v6]:port` for IPv6) into its parts.
pub fn split_host_port(s: &str) -> anyhow::Result<(String, u16)> {
    let (host, port) = s
        .rsplit_once(':')
        .ok_or_else(|| anyhow::anyhow!("{s:?}: want HOST:PORT"))?;
    let port: u16 = port
        .parse()
        .ok()
        .filter(|p| *p != 0)
        .ok_or_else(|| anyhow::anyhow!("{s:?}: bad port"))?;
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if !valid_host(host) || host.contains(['[', ']']) {
        bail!("{s:?}: bad host");
    }
    Ok((host.to_string(), port))
}

/// `host:port` with IPv6 literals in brackets.
pub fn join_host_port(host: &str, port: u16) -> String {
    if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    }
}

/// The parts of a proxy URL such as `https://proxy:TOKEN@192.168.222.1:3129`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProxyUrl {
    pub https: bool,
    pub ip: IpAddr,
    pub port: Option<u16>,
    pub token: Option<String>,
}

/// Parses an `HTTP(S)_PROXY`-style URL whose host is an IP address. The
/// token is the password (or, without one, the user name).
pub fn parse_proxy_url(s: &str) -> anyhow::Result<ProxyUrl> {
    let s = s.trim();
    let (https, rest) = if let Some(r) = s.strip_prefix("https://") {
        (true, r)
    } else if let Some(r) = s.strip_prefix("http://") {
        (false, r)
    } else {
        bail!("proxy URL {s:?} must start with http:// or https://");
    };
    let rest = rest.split('/').next().unwrap_or("");
    let (userinfo, hostport) = match rest.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, rest),
    };
    let token = userinfo.and_then(|u| {
        let t = match u.split_once(':') {
            Some((_, p)) => p,
            None => u,
        };
        (!t.is_empty()).then(|| t.to_string())
    });
    let (host, port) = if hostport.starts_with('[') || hostport.matches(':').count() == 1 {
        match hostport.rsplit_once(':') {
            Some((h, p)) if !h.ends_with(':') => (h, Some(p)),
            _ => (hostport, None),
        }
    } else {
        (hostport, None)
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let ip: IpAddr = host
        .parse()
        .with_context(|| format!("proxy URL {s:?}: the host must be an IP address"))?;
    let port = port
        .map(|p| p.parse::<u16>())
        .transpose()
        .with_context(|| format!("proxy URL {s:?}: bad port"))?;
    Ok(ProxyUrl {
        https,
        ip,
        port,
        token,
    })
}

/// The parts of a DoH URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DohUrl {
    pub host: String,
    pub port: u16,
    pub path: String,
}

pub fn parse_doh_url(s: &str) -> anyhow::Result<DohUrl> {
    let rest = s
        .strip_prefix("https://")
        .ok_or_else(|| anyhow::anyhow!("DoH URL {s:?} must start with https://"))?;
    let (hostport, path) = match rest.find('/') {
        Some(i) => (&rest[..i], &rest[i..]),
        None => (rest, "/dns-query"),
    };
    let (host, port) = match hostport.rsplit_once(':') {
        Some((h, p)) if !hostport.ends_with(']') => (
            h,
            p.parse()
                .with_context(|| format!("DoH URL {s:?}: bad port"))?,
        ),
        _ => (hostport, 443),
    };
    let host = host.trim_start_matches('[').trim_end_matches(']');
    if !valid_host(host) {
        bail!("DoH URL {s:?}: bad host");
    }
    Ok(DohUrl {
        host: host.to_string(),
        port,
        path: path.to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_mode() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("sub/proxy.json");
        let mut cfg = ProxyConfig {
            proxy_ip: "192.168.223.1".parse().unwrap(),
            token: "s3cret".into(),
            ..Default::default()
        };
        cfg.add_tunnel(Tunnel {
            name: "pg".into(),
            listen: "127.0.0.1:5432".parse().unwrap(),
            dest: "db.internal:5432".into(),
        })
        .unwrap();
        cfg.restore.resolv_conf = Some(Saved::Symlink("../run/x".into()));
        cfg.restore.docker_merged = true;
        cfg.restore.docker_proxies = Some(serde_json::json!({"http-proxy": "x"}));
        cfg.save(&path).unwrap();
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            std::fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(ProxyConfig::load(&path).unwrap(), cfg);
        // Unknown and missing fields fall back to defaults.
        std::fs::write(&path, r#"{"token": "t", "extra": 1}"#).unwrap();
        let c = ProxyConfig::load(&path).unwrap();
        assert_eq!(c.token, "t");
        assert_eq!(c.https_port, 3129);
        assert!(c.dns);
        assert_eq!(c.http_proxy_url(), "http://proxy:t@192.168.222.1:3128");
    }

    #[test]
    fn tunnels() {
        let mut c = ProxyConfig::default();
        let t = |name: &str, listen: &str, dest: &str| Tunnel {
            name: name.into(),
            listen: listen.parse().unwrap(),
            dest: dest.into(),
        };
        c.add_tunnel(t("a", "127.0.0.1:1", "h:1")).unwrap();
        c.add_tunnel(t("b", "127.0.0.1:2", "h:2")).unwrap();
        // Same name replaces.
        c.add_tunnel(t("a", "127.0.0.1:3", "h:3")).unwrap();
        assert_eq!(c.tunnels.len(), 2);
        assert_eq!(c.tunnels[0].dest, "h:3");
        assert!(c.add_tunnel(t("c", "127.0.0.1:2", "h:2")).is_err());
        assert!(c.add_tunnel(t("bad name", "127.0.0.1:9", "h:2")).is_err());
        assert!(c.add_tunnel(t("d", "127.0.0.1:9", "no-port")).is_err());
        assert!(c.add_tunnel(t("d", "127.0.0.1:9", "a b:1")).is_err());
        assert_eq!(c.remove_tunnel("b").unwrap().dest, "h:2");
        assert!(c.remove_tunnel("b").is_err());
    }

    #[test]
    fn host_ports() {
        assert_eq!(split_host_port("a.b:22").unwrap(), ("a.b".into(), 22));
        assert_eq!(split_host_port("[::1]:22").unwrap(), ("::1".into(), 22));
        assert!(split_host_port("a.b:0").is_err());
        assert!(split_host_port("a\r\nb:1").is_err());
        assert_eq!(join_host_port("::1", 22), "[::1]:22");
        assert_eq!(join_host_port("1.2.3.4", 22), "1.2.3.4:22");
    }

    #[test]
    fn proxy_urls() {
        let u = parse_proxy_url("https://proxy:T0k@192.168.222.1:3129").unwrap();
        assert_eq!(
            u,
            ProxyUrl {
                https: true,
                ip: "192.168.222.1".parse().unwrap(),
                port: Some(3129),
                token: Some("T0k".into())
            }
        );
        let u = parse_proxy_url("http://:abc@10.0.0.1:3128/").unwrap();
        assert_eq!(u.token.as_deref(), Some("abc"));
        assert!(!u.https);
        let u = parse_proxy_url("http://10.0.0.1").unwrap();
        assert_eq!((u.port, u.token), (None, None));
        let u = parse_proxy_url("http://t@[fd00::1]:8080").unwrap();
        assert_eq!(u.ip, "fd00::1".parse::<IpAddr>().unwrap());
        assert_eq!(u.port, Some(8080));
        assert!(parse_proxy_url("socks5://1.2.3.4").is_err());
        assert!(parse_proxy_url("http://proxy.example.com:3128").is_err());
    }

    #[test]
    fn doh_urls() {
        assert_eq!(
            parse_doh_url(DEFAULT_DOH_URL).unwrap(),
            DohUrl {
                host: "cloudflare-dns.com".into(),
                port: 443,
                path: "/dns-query".into()
            }
        );
        let u = parse_doh_url("https://doh.test:8443/q?x=1").unwrap();
        assert_eq!(
            (u.host.as_str(), u.port, u.path.as_str()),
            ("doh.test", 8443, "/q?x=1")
        );
        assert!(parse_doh_url("http://x/").is_err());
    }
}
