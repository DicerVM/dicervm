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
use dicer_net::{NetworkConfig, NetworkSpec};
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
    #[serde(default)]
    pub github_user: String,
    #[serde(default)]
    pub ssh_keys: Vec<String>,
    #[serde(default)]
    pub insecure_registry: bool,
    #[serde(flatten)]
    pub unknown: BTreeMap<String, serde_norway::Value>,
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
    #[serde(default)]
    pub persistent: bool,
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
    #[serde(flatten)]
    pub unknown: BTreeMap<String, serde_norway::Value>,
}

fn one() -> u32 {
    1
}
fn two() -> u32 {
    2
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

    pub fn network_spec(&self) -> anyhow::Result<NetworkSpec> {
        Ok(NetworkSpec::from_config(
            &self.name,
            &self.network,
            &self.dns_servers,
        )?)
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
        let cfg = file.config;
        cfg.validate()?;
        Ok(cfg)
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
        let mut seen = std::collections::HashSet::new();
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
        assert!(g.persistent);
        assert_eq!(cfg.api.port, 8080);
        assert!(cfg.api.auth.enabled);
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
}
