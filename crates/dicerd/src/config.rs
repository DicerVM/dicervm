//! Daemon configuration. Accepts SlicerVM's `slicer.yaml` schema:
//!
//! ```yaml
//! config:
//!   host_groups:
//!     - name: sbox
//!       count: 0
//!       vcpu: 2
//!       ram_gb: 4
//!       network: { bridge: brsbox0, tap_prefix: sbox, gateway: 192.168.137.1/24 }
//!   image: ghcr.io/dicervm/dicer-systemd:6.1-x86_64-latest
//!   hypervisor: firecracker
//!   api: { port: 8080, bind_address: 127.0.0.1, auth: { enabled: true } }
//! ```

use anyhow::{Context, bail};
use dicer_net::{NetRule, NetworkConfig, NetworkSpec};
use serde::Deserialize;
use std::{collections::BTreeMap, path::PathBuf, time::Duration};

#[derive(Debug, Deserialize)]
pub struct File {
    pub config: Config,
}

#[derive(Debug, Clone, Deserialize)]
pub struct Config {
    #[serde(default)]
    pub host_groups: Vec<HostGroupConfig>,
    #[serde(default)]
    pub image: String,
    /// OCI image holding the kernel at `/boot/vmlinux` (defaults to `image`).
    #[serde(default)]
    pub kernel_image: String,
    /// Kernel file on the host; overrides `kernel_image`.
    #[serde(default)]
    pub kernel_file: String,
    #[serde(default = "default_hypervisor")]
    pub hypervisor: String,
    #[serde(default)]
    pub api: ApiConfig,
    #[serde(default = "yes")]
    pub graceful_shutdown: bool,
    /// How long a VM may take to shut down before it is killed: a Go duration
    /// (`90s`, `2m`) or a number of seconds. Default 1m.
    #[serde(default)]
    pub shutdown_timeout: Option<DurationValue>,
    /// On daemon shutdown, snapshot running persistent VMs to disk and
    /// restore them on the next start (Slicer's `--suspend-on-shutdown`).
    /// Host groups can override it.
    #[serde(default)]
    pub suspend_on_shutdown: bool,
    /// GitHub user whose public keys (`https://github.com/<user>.keys`)
    /// every VM gets, fetched when the VM is created.
    #[serde(default)]
    pub github_user: String,
    #[serde(default)]
    pub ssh_keys: Vec<String>,
    /// Registries pulled from over plain HTTP or TLS without verification:
    /// `true` for every registry, or a list of `host[:port]`.
    #[serde(default)]
    pub insecure_registry: InsecureRegistry,
    #[serde(flatten)]
    pub unknown: BTreeMap<String, serde_norway::Value>,
}

/// `insecure_registry`: `true`/`false`, or a list of registry hosts.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(untagged)]
pub enum InsecureRegistry {
    #[default]
    None,
    All(bool),
    Hosts(Vec<String>),
}

impl InsecureRegistry {
    /// The hosts for [`dicer_image::ImageConfig::insecure_registries`]
    /// (`*` for all).
    pub fn hosts(&self) -> Vec<String> {
        match self {
            Self::None | Self::All(false) => vec![],
            Self::All(true) => vec!["*".into()],
            Self::Hosts(h) => h.iter().map(|h| h.trim().to_string()).collect(),
        }
    }

    fn validate(&self) -> anyhow::Result<()> {
        for h in self.hosts() {
            if h != "*" && !dicer_image::valid_registry_host(&h) {
                bail!("insecure_registry: invalid registry host {h:?} (want host or host:port)");
            }
        }
        Ok(())
    }
}

/// A duration in the config: a Go duration string or a number of seconds.
#[derive(Debug, Clone, Deserialize)]
#[serde(untagged)]
pub enum DurationValue {
    Seconds(u64),
    Text(String),
}

impl DurationValue {
    pub fn parse(&self) -> anyhow::Result<Duration> {
        match self {
            Self::Seconds(n) => Ok(Duration::from_secs(*n)),
            Self::Text(s) => dicer_types::parse_go_duration(s.trim())
                .map_err(|e| anyhow::anyhow!("invalid duration {s:?}: {e}")),
        }
    }
}

/// Default for `shutdown_timeout`.
pub const DEFAULT_SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(60);

fn default_hypervisor() -> String {
    "firecracker".into()
}
fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize)]
pub struct ApiConfig {
    #[serde(default = "default_port")]
    pub port: u16,
    #[serde(default = "default_bind")]
    pub bind_address: String,
    /// Unix socket path (no auth). Takes precedence over port/bind_address.
    #[serde(default)]
    pub socket: String,
    #[serde(default)]
    pub auth: AuthConfig,
}

impl Default for ApiConfig {
    fn default() -> Self {
        Self {
            port: default_port(),
            bind_address: default_bind(),
            socket: String::new(),
            auth: AuthConfig::default(),
        }
    }
}

fn default_port() -> u16 {
    8080
}
fn default_bind() -> String {
    "127.0.0.1".into()
}

#[derive(Debug, Clone, Deserialize)]
pub struct AuthConfig {
    #[serde(default = "yes")]
    pub enabled: bool,
}

impl Default for AuthConfig {
    fn default() -> Self {
        Self { enabled: true }
    }
}

#[derive(Debug, Clone, Deserialize)]
pub struct HostGroupConfig {
    pub name: String,
    #[serde(default = "one")]
    pub count: u32,
    /// Upper bound on VMs in the group (0 = unlimited).
    #[serde(default)]
    pub max_count: u32,
    #[serde(default = "two", alias = "cpus")]
    pub vcpu: u32,
    #[serde(default)]
    pub ram_gb: u64,
    #[serde(default)]
    pub ram_mb: u64,
    #[serde(default)]
    pub ram_bytes: u64,
    #[serde(default)]
    pub storage: String,
    #[serde(default)]
    pub storage_size: String,
    /// Whether the `count` VMs survive daemon restarts (default true).
    #[serde(default)]
    pub persistent: Option<bool>,
    #[serde(default)]
    pub userdata: String,
    #[serde(default)]
    pub userdata_file: String,
    #[serde(default)]
    pub dns_servers: Vec<String>,
    #[serde(default)]
    pub network: NetworkConfig,
    #[serde(default)]
    pub gpu_count: u32,
    /// Per-group image override.
    #[serde(default)]
    pub image: String,
    /// CA certificates the group's VMs trust.
    #[serde(default)]
    pub ca: crate::ca::CaConfig,
    /// The egress proxy for the group's VMs, run by the daemon (DicerVM
    /// extension). `proxy: {}` or `proxy: true` uses the defaults.
    #[serde(default, deserialize_with = "proxy_setting")]
    pub proxy: Option<ProxyConfig>,
    /// Overrides the top-level `suspend_on_shutdown` for this group.
    #[serde(default)]
    pub suspend_on_shutdown: Option<bool>,
    #[serde(flatten)]
    pub unknown: BTreeMap<String, serde_norway::Value>,
}

/// The `proxy:` block of a host group.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ProxyConfig {
    /// Listen address, or ADDRESS/PREFIX. An address no interface has is
    /// put on a dummy interface while the daemon runs.
    pub bind: String,
    /// `strict` or `audit`.
    pub mode: String,
    /// Ranges the proxy never connects to. Unset: [`dicer_proxy::egress::DEFAULT_DENY`]
    /// plus the subnets of the host's own addresses.
    pub deny_cidrs: Option<Vec<String>>,
    /// 0 picks a free port.
    pub http_port: u16,
    pub https_port: u16,
    /// Log every stage of each connection.
    pub trace: bool,
    /// Extra names or addresses for the listener certificate.
    pub sans: Vec<String>,
}

pub const DEFAULT_PROXY_BIND: &str = "192.168.222.1";

impl Default for ProxyConfig {
    fn default() -> Self {
        Self {
            bind: DEFAULT_PROXY_BIND.into(),
            mode: "strict".into(),
            deny_cidrs: None,
            http_port: 3128,
            https_port: 3129,
            trace: false,
            sans: vec![],
        }
    }
}

impl ProxyConfig {
    pub fn bind(&self) -> anyhow::Result<dicer_proxy::netdev::Bind> {
        let b: dicer_proxy::netdev::Bind = self
            .bind
            .trim()
            .parse()
            .map_err(|e: String| anyhow::anyhow!(e))?;
        if b.ip.is_unspecified() {
            bail!("bind {:?}: give the address VMs connect to", self.bind);
        }
        if !b.ip.is_ipv4() {
            bail!("bind {:?}: only IPv4 addresses are supported", self.bind);
        }
        Ok(b)
    }

    pub fn mode(&self) -> anyhow::Result<dicer_proxy::Mode> {
        self.mode
            .trim()
            .parse()
            .map_err(|e: String| anyhow::anyhow!(e))
    }

    /// The configured deny list; `None` means the default.
    pub fn deny_cidrs(&self) -> anyhow::Result<Option<Vec<ipnet::IpNet>>> {
        let Some(list) = &self.deny_cidrs else {
            return Ok(None);
        };
        list.iter()
            .map(|s| {
                let s = s.trim();
                s.parse::<ipnet::IpNet>()
                    .map(|n| n.trunc())
                    .or_else(|_| s.parse::<std::net::IpAddr>().map(ipnet::IpNet::from))
                    .map_err(|_| anyhow::anyhow!("deny_cidrs: bad CIDR {s:?}"))
            })
            .collect::<anyhow::Result<Vec<_>>>()
            .map(Some)
    }

    fn validate(&self) -> anyhow::Result<()> {
        self.bind()?;
        self.mode()?;
        self.deny_cidrs()?;
        if self.http_port != 0 && self.http_port == self.https_port {
            bail!("http_port and https_port are both {}", self.http_port);
        }
        Ok(())
    }
}

/// `proxy:` as a block, `true`/`false`, or empty.
fn proxy_setting<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<ProxyConfig>, D::Error> {
    use serde::de::Error;
    use serde_norway::Value;
    match Value::deserialize(d)? {
        Value::Null | Value::Bool(false) => Ok(None),
        Value::Bool(true) => Ok(Some(ProxyConfig::default())),
        v => serde_norway::from_value(v)
            .map(Some)
            .map_err(|e| D::Error::custom(format!("proxy: {e}"))),
    }
}

fn one() -> u32 {
    1
}
fn two() -> u32 {
    2
}

/// Parses a size such as `25G`, `25GB`, `25GiB`, `512M` or `1073741824`.
/// Units are powers of 1024 (as containerd's `base_image_size`): K, M, G, T,
/// optionally followed by `B` or `iB`.
pub fn parse_size(s: &str) -> anyhow::Result<u64> {
    let t = s.trim();
    let split = t.find(|c: char| !c.is_ascii_digit()).unwrap_or(t.len());
    let (num, unit) = t.split_at(split);
    let n: u64 = num.parse().with_context(|| format!("invalid size {s:?}"))?;
    let unit = unit.trim().to_ascii_uppercase();
    let unit = unit
        .strip_suffix("IB")
        .or_else(|| unit.strip_suffix('B'))
        .unwrap_or(&unit);
    let shift = match unit {
        "" => 0,
        "K" => 10,
        "M" => 20,
        "G" => 30,
        "T" => 40,
        _ => bail!("invalid size {s:?}: use a number with K, M, G or T"),
    };
    n.checked_mul(1 << shift)
        .with_context(|| format!("size {s:?} is too large"))
}

impl HostGroupConfig {
    /// RAM per VM in bytes; `ram_bytes`, `ram_mb` and `ram_gb` are alternatives
    /// (default 4 GiB).
    pub fn ram_bytes(&self) -> u64 {
        if self.ram_bytes > 0 {
            self.ram_bytes
        } else if self.ram_mb > 0 {
            self.ram_mb << 20
        } else if self.ram_gb > 0 {
            self.ram_gb << 30
        } else {
            4 << 30
        }
    }

    /// Root disk size in bytes from `storage_size`; 0 when unset (the devmapper
    /// pool's `base_image_size`).
    pub fn storage_size_bytes(&self) -> anyhow::Result<u64> {
        if self.storage_size.trim().is_empty() {
            return Ok(0);
        }
        parse_size(&self.storage_size)
            .with_context(|| format!("host group {}: storage_size", self.name))
    }

    pub fn network_spec(&self) -> anyhow::Result<NetworkSpec> {
        let mut spec = NetworkSpec::from_config(&self.name, &self.network, &self.dns_servers)?;
        self.add_proxy_allow(&mut spec);
        Ok(spec)
    }

    /// The proxy's ports as `allow` entries.
    pub fn proxy_allow(&self) -> Vec<NetRule> {
        let Some(p) = &self.proxy else {
            return vec![];
        };
        let Ok(b) = p.bind() else {
            return vec![];
        };
        let std::net::IpAddr::V4(ip) = b.ip else {
            return vec![];
        };
        [p.http_port, p.https_port]
            .into_iter()
            .filter(|port| *port != 0)
            .map(|port| NetRule {
                net: ip.into(),
                port: Some(port),
            })
            .collect()
    }

    /// Lets the group's VMs reach its proxy when the `allow`/`drop` lists
    /// would keep them out: when there is an `allow` list, or a `drop`
    /// entry for every address. Without either, nothing is dropped (and an
    /// `allow` entry would drop the rest), so the lists are left alone.
    pub fn add_proxy_allow(&self, spec: &mut NetworkSpec) {
        if spec.mode == dicer_net::Mode::Macvtap {
            return;
        }
        let restricted = !spec.allow.is_empty()
            || spec
                .drop
                .iter()
                .any(|r| r.net.prefix_len() == 0 && r.port.is_none());
        if !restricted {
            return;
        }
        for r in self.proxy_allow() {
            if !spec.allow.contains(&r) {
                spec.allow.push(r);
            }
        }
    }

    pub fn userdata(&self) -> anyhow::Result<String> {
        if !self.userdata_file.is_empty() {
            return std::fs::read_to_string(&self.userdata_file)
                .with_context(|| format!("read userdata_file {}", self.userdata_file));
        }
        Ok(self.userdata.clone())
    }
}

impl Config {
    pub fn load(path: &std::path::Path) -> anyhow::Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        Self::parse(&text)
    }

    pub fn parse(text: &str) -> anyhow::Result<Self> {
        let file: File = serde_norway::from_str(text).context("parse config")?;
        let mut cfg = file.config;
        cfg.validate()?;
        for g in &mut cfg.host_groups {
            if g.proxy.is_some() && !g.ca.generate {
                tracing::info!(
                    "config: host group {}: proxy needs the group CA; enabling ca.generate",
                    g.name
                );
                g.ca.generate = true;
            }
        }
        Ok(cfg)
    }

    /// Host groups with a `proxy:` block.
    pub fn proxy_groups(&self) -> impl Iterator<Item = (&HostGroupConfig, &ProxyConfig)> {
        self.host_groups
            .iter()
            .filter_map(|g| g.proxy.as_ref().map(|p| (g, p)))
    }

    fn validate(&self) -> anyhow::Result<()> {
        for k in self.unknown.keys() {
            tracing::warn!("config: ignoring unsupported field {k:?}");
        }
        if self.hypervisor != "firecracker" {
            bail!(
                "hypervisor {:?} is not supported; only firecracker is",
                self.hypervisor
            );
        }
        if let Some(t) = &self.shutdown_timeout {
            t.parse().context("shutdown_timeout")?;
        }
        let gh = self.github_user.trim();
        if !gh.is_empty() && !crate::ghkeys::valid_user(gh) {
            bail!("github_user {gh:?} is not a valid GitHub user name");
        }
        self.insecure_registry.validate()?;
        let mut seen = std::collections::HashSet::new();
        let mut binds: Vec<(&String, std::net::IpAddr)> = vec![];
        for g in &self.host_groups {
            if g.name.is_empty()
                || !g
                    .name
                    .chars()
                    .all(|c| c.is_ascii_alphanumeric() || c == '-')
            {
                bail!("invalid host group name {:?}", g.name);
            }
            if !seen.insert(&g.name) {
                bail!("duplicate host group {:?}", g.name);
            }
            for k in g.unknown.keys() {
                tracing::warn!(
                    "config: host group {}: ignoring unsupported field {k:?}",
                    g.name
                );
            }
            if g.gpu_count > 0 {
                tracing::warn!("config: host group {}: gpu_count is not supported", g.name);
            }
            if !g.storage.is_empty() && g.storage != "devmapper" && g.storage != "image" {
                bail!(
                    "host group {}: storage {:?} is not supported (use devmapper)",
                    g.name,
                    g.storage
                );
            }
            g.storage_size_bytes()?;
            if let Some(p) = &g.proxy {
                p.validate()
                    .with_context(|| format!("host group {}: proxy", g.name))?;
                let ip = p.bind()?.ip;
                if let Some((other, _)) = binds.iter().find(|(_, b)| *b == ip) {
                    bail!(
                        "host groups {other} and {} both have proxy.bind {ip}; each group's proxy needs its own address",
                        g.name
                    );
                }
                binds.push((&g.name, ip));
            }
            g.network_spec()
                .with_context(|| format!("host group {}", g.name))?;
            for f in &g.ca.files {
                if f.trim().is_empty() {
                    bail!("host group {}: empty path in ca.files", g.name);
                }
            }
        }
        Ok(())
    }

    /// `shutdown_timeout`, or [`DEFAULT_SHUTDOWN_TIMEOUT`] when unset.
    pub fn shutdown_timeout(&self) -> Duration {
        self.shutdown_timeout
            .as_ref()
            .and_then(|t| t.parse().ok())
            .unwrap_or(DEFAULT_SHUTDOWN_TIMEOUT)
    }

    pub fn group(&self, name: &str) -> Option<&HostGroupConfig> {
        self.host_groups.iter().find(|g| g.name == name)
    }

    /// Whether the group's VMs are suspended, not stopped, on daemon shutdown.
    pub fn suspend_on_shutdown(&self, group: &str) -> bool {
        self.group(group)
            .and_then(|g| g.suspend_on_shutdown)
            .unwrap_or(self.suspend_on_shutdown)
    }

    pub fn image_for(&self, g: &HostGroupConfig) -> String {
        if g.image.is_empty() {
            self.image.clone()
        } else {
            g.image.clone()
        }
    }
}

/// Where the daemon keeps its files.
#[derive(Debug, Clone)]
pub struct Paths {
    pub state_dir: PathBuf,
    pub run_dir: PathBuf,
    pub log_dir: PathBuf,
}

impl Paths {
    pub fn token_file(&self) -> PathBuf {
        self.state_dir.join("auth/token")
    }
    pub fn state_file(&self) -> PathBuf {
        self.state_dir.join("state.json")
    }
    pub fn ca_dir(&self, group: &str) -> PathBuf {
        crate::ca::ca_dir(&self.state_dir, group)
    }
    pub fn secrets_dir(&self) -> PathBuf {
        self.state_dir.join("secrets")
    }
    pub fn snapshots_dir(&self) -> PathBuf {
        self.state_dir.join("snapshots")
    }
    pub fn vm_run_dir(&self, hostname: &str) -> PathBuf {
        self.run_dir.join("vms").join(hostname)
    }
    pub fn console_log(&self, hostname: &str) -> PathBuf {
        self.log_dir.join(format!("{hostname}.txt"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_slicer_walkthrough_config() {
        let cfg = Config::parse(
            r#"
config:
  host_groups:
    - name: vm
      storage: image
      storage_size: 25G
      persistent: true
      count: 0
      vcpu: 2
      ram_gb: 4
      network:
        bridge: brvm0
        tap_prefix: vm
        gateway: 192.168.137.1/24
  image: "ghcr.io/openfaasltd/slicer-systemd:6.1.90-x86_64-latest"
  hypervisor: firecracker
  api:
    port: 8080
    bind_address: "127.0.0.1"
    auth:
      enabled: true
"#,
        )
        .unwrap();
        let g = &cfg.host_groups[0];
        assert_eq!(g.count, 0);
        assert_eq!(g.ram_bytes(), 4 << 30);
        assert_eq!(g.storage_size_bytes().unwrap(), 25 << 30);
        assert_eq!(g.persistent, Some(true));
        assert_eq!(cfg.api.port, 8080);
        assert!(cfg.api.auth.enabled);
    }

    #[test]
    fn sizes() {
        for (s, n) in [
            ("25G", 25u64 << 30),
            ("25GB", 25 << 30),
            ("25gib", 25 << 30),
            (" 512M ", 512 << 20),
            ("1T", 1 << 40),
            ("4096", 4096),
            ("8 KiB", 8 << 10),
        ] {
            assert_eq!(parse_size(s).unwrap(), n, "{s}");
        }
        for bad in ["", "G", "1.5G", "-1G", "10X", "99999999999T"] {
            assert!(parse_size(bad).is_err(), "{bad}");
        }
        assert!(
            Config::parse("config:\n  host_groups:\n    - name: a\n      storage_size: lots\n")
                .is_err()
        );
    }

    #[test]
    fn defaults_and_unknown_fields() {
        let cfg = Config::parse(
            "config:\n  host_groups:\n    - name: a\n      share_home: true\n  pci: {}\n",
        )
        .unwrap();
        assert_eq!(cfg.host_groups[0].count, 1);
        assert_eq!(cfg.host_groups[0].vcpu, 2);
        assert!(cfg.unknown.contains_key("pci"));
        assert!(Config::parse("config:\n  hypervisor: qemu\n").is_err());
    }

    fn group(extra: &str) -> anyhow::Result<HostGroupConfig> {
        Config::parse(&format!(
            "config:\n  host_groups:\n    - name: sbox\n{extra}"
        ))
        .map(|c| c.host_groups[0].clone())
    }

    #[test]
    fn proxy_block() {
        let g = group("      proxy: {}\n").unwrap();
        assert_eq!(g.proxy, Some(ProxyConfig::default()));
        // The proxy needs the group CA.
        assert!(g.ca.generate);
        let g = group("      proxy: true\n").unwrap();
        assert_eq!(g.proxy, Some(ProxyConfig::default()));
        let g = group("      proxy: false\n").unwrap();
        assert_eq!(g.proxy, None);
        assert!(!g.ca.generate);
        assert_eq!(group("      proxy:\n").unwrap().proxy, None);

        let g = group(
            "      ca: {files: [/etc/ssl/x.pem]}\n      proxy:\n        bind: 192.168.230.1/24\n        mode: audit\n        deny_cidrs: [10.0.0.0/8, 1.2.3.4]\n        http_port: 8080\n        https_port: 8443\n        trace: true\n",
        )
        .unwrap();
        assert!(g.ca.generate);
        assert_eq!(g.ca.files, vec!["/etc/ssl/x.pem"]);
        let p = g.proxy.unwrap();
        assert_eq!(p.bind().unwrap().prefix, Some(24));
        assert_eq!(p.mode().unwrap(), dicer_proxy::Mode::Audit);
        assert_eq!(
            p.deny_cidrs().unwrap().unwrap(),
            vec![
                "10.0.0.0/8".parse::<ipnet::IpNet>().unwrap(),
                "1.2.3.4/32".parse().unwrap()
            ]
        );
        assert!(p.trace);
        // An empty list denies nothing; unset means the default.
        let g = group("      proxy: {deny_cidrs: []}\n").unwrap();
        assert_eq!(g.proxy.unwrap().deny_cidrs().unwrap(), Some(vec![]));

        for bad in [
            "      proxy: {mode: lax}\n",
            "      proxy: {bind: 0.0.0.0}\n",
            "      proxy: {bind: nope}\n",
            "      proxy: {bind: '::1'}\n",
            "      proxy: {deny_cidrs: [nope]}\n",
            "      proxy: {http_port: 3129}\n",
            "      proxy: {bnd: 1.2.3.4}\n",
            "      proxy: 3\n",
        ] {
            assert!(group(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn proxy_allow_entries() {
        let allow = |extra: &str| -> Vec<String> {
            group(extra)
                .unwrap()
                .network_spec()
                .unwrap()
                .allow
                .iter()
                .map(|r| r.to_string())
                .collect()
        };
        let both = vec!["192.168.222.1/32:3128", "192.168.222.1/32:3129"];
        // Everything dropped: the proxy's ports are let through.
        assert_eq!(
            allow("      network: {mode: isolated, drop: [0.0.0.0/0]}\n      proxy: {}\n"),
            both
        );
        // An allow list gets them added; an explicit entry is not repeated.
        assert_eq!(
            allow(
                "      network: {mode: isolated, allow: [192.168.222.1:3128, 1.1.1.1]}\n      proxy: {}\n"
            ),
            vec![
                "192.168.222.1/32:3128",
                "1.1.1.1/32",
                "192.168.222.1/32:3129"
            ]
        );
        // Nothing restricted: adding allow entries would drop the rest.
        assert!(allow("      network: {mode: isolated}\n      proxy: {}\n").is_empty());
        assert!(allow("      network: {drop: [10.0.0.0/8]}\n      proxy: {}\n").is_empty());
        // Without a proxy nothing changes.
        assert!(allow("      network: {mode: isolated, drop: [0.0.0.0/0]}\n").is_empty());
        // Custom address and ports; port 0 (any free port) gets no entry.
        assert_eq!(
            allow(
                "      network: {drop: [0.0.0.0/0]}\n      proxy: {bind: 10.9.0.1/24, http_port: 0, https_port: 4443}\n"
            ),
            vec!["10.9.0.1/32:4443"]
        );
    }

    #[test]
    fn proxy_binds_differ_per_group() {
        let two = |a: &str, b: &str| {
            Config::parse(&format!(
                "config:\n  host_groups:\n    - name: a\n      proxy: {{bind: {a}}}\n    - name: b\n      proxy: {{bind: {b}}}\n"
            ))
        };
        let err = two("192.168.225.1", "192.168.225.1/24").unwrap_err();
        assert!(
            format!("{err:#}").contains("both have proxy.bind"),
            "{err:#}"
        );
        assert!(Config::parse("config:\n  host_groups:\n    - name: a\n      proxy: {}\n    - name: b\n      proxy: {}\n").is_err());
        let cfg = two("192.168.225.1", "192.168.226.1").unwrap();
        assert_eq!(cfg.proxy_groups().count(), 2);
    }

    #[test]
    fn persistent_github_user_insecure_registry() {
        assert_eq!(group("").unwrap().persistent, None);
        assert_eq!(
            group("      persistent: false\n").unwrap().persistent,
            Some(false)
        );

        let cfg = Config::parse("config: {}\n").unwrap();
        assert_eq!(cfg.insecure_registry, InsecureRegistry::None);
        assert!(cfg.insecure_registry.hosts().is_empty());
        let hosts = |y: &str| Config::parse(y).map(|c| c.insecure_registry.hosts());
        assert!(
            hosts("config:\n  insecure_registry: false\n")
                .unwrap()
                .is_empty()
        );
        assert_eq!(
            hosts("config:\n  insecure_registry: true\n").unwrap(),
            vec!["*"]
        );
        assert_eq!(
            hosts("config:\n  insecure_registry: [reg.lan:5000, 10.0.0.2]\n").unwrap(),
            vec!["reg.lan:5000", "10.0.0.2"]
        );
        for bad in [
            "config:\n  insecure_registry: [http://reg.lan]\n",
            "config:\n  insecure_registry: [reg.lan/x]\n",
            "config:\n  insecure_registry: yes please\n",
            "config:\n  github_user: no/such\n",
        ] {
            assert!(Config::parse(bad).is_err(), "{bad}");
        }
        let cfg = Config::parse("config:\n  github_user: octocat\n").unwrap();
        assert_eq!(cfg.github_user, "octocat");
    }

    #[test]
    fn shutdown_timeout() {
        let t = |y: &str| Config::parse(y).map(|c| c.shutdown_timeout());
        assert_eq!(t("config: {}\n").unwrap(), Duration::from_secs(60));
        assert_eq!(
            t("config:\n  shutdown_timeout: 90s\n").unwrap(),
            Duration::from_secs(90)
        );
        assert_eq!(
            t("config:\n  shutdown_timeout: 2m30s\n").unwrap(),
            Duration::from_secs(150)
        );
        assert_eq!(
            t("config:\n  shutdown_timeout: 5\n").unwrap(),
            Duration::from_secs(5)
        );
        assert!(t("config:\n  shutdown_timeout: soon\n").is_err());
    }

    #[test]
    fn suspend_on_shutdown() {
        let groups = "  host_groups:\n    - name: a\n    - name: b\n      suspend_on_shutdown: false\n    - name: c\n      suspend_on_shutdown: true\n";
        let cfg = Config::parse(&format!("config:\n{groups}")).unwrap();
        assert!(!cfg.suspend_on_shutdown);
        assert_eq!(
            ["a", "b", "c"].map(|g| cfg.suspend_on_shutdown(g)),
            [false, false, true]
        );
        let cfg =
            Config::parse(&format!("config:\n  suspend_on_shutdown: true\n{groups}")).unwrap();
        assert_eq!(
            ["a", "b", "c"].map(|g| cfg.suspend_on_shutdown(g)),
            [true, false, true]
        );
        assert!(cfg.unknown.is_empty());
    }
}
