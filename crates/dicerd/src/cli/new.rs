//! `dicer new`: print a daemon config (SlicerVM's `slicer.yaml` schema) for
//! one host group.

use anyhow::{Context, bail};
use clap::{ArgAction, Args, ValueEnum};
use dicer_net::{
    IFNAMSIZ_MAX, Ipv4Net,
    config::{MAX_TAP_PREFIX, parse_range, parse_rule},
};
use serde::Serialize;
use std::{net::Ipv4Addr, path::PathBuf};

/// The image used when `--image` is not given, for the host's architecture.
pub fn default_image() -> &'static str {
    if cfg!(target_arch = "aarch64") {
        "ghcr.io/dicervm/dicer-systemd:6.1-aarch64-latest"
    } else {
        "ghcr.io/dicervm/dicer-systemd:6.1-x86_64-latest"
    }
}

const DEFAULT_CIDR: &str = "192.168.137.0/24";

#[derive(Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum NetMode {
    /// A bridge per host group, NAT to the outside (default).
    Bridge,
    /// A network namespace per VM; VMs cannot reach each other or the host.
    Isolated,
    /// VMs directly on the LAN through a macvtap device.
    Macvtap,
}

#[derive(Args)]
pub struct NewArgs {
    /// Host group name; also names the bridge and TAP devices.
    pub hostgroup: String,
    /// VMs to start with the daemon (0: create them through the API).
    #[arg(long, default_value_t = 1)]
    pub count: u32,
    /// vCPUs per VM.
    #[arg(long, alias = "vcpu", default_value_t = 2)]
    pub cpu: u32,
    /// RAM per VM in GiB.
    #[arg(long, default_value_t = 4)]
    pub ram: u64,
    /// Networking mode.
    #[arg(long, value_enum, default_value = "bridge")]
    pub net: NetMode,
    /// Subnet for bridge mode (the gateway is its first address), or the LAN
    /// gateway with prefix for macvtap (e.g. 192.168.1.1/24).
    /// Default 192.168.137.0/24 in bridge mode.
    #[arg(long)]
    pub cidr: Option<String>,
    /// Allocate VM addresses from this range only (`first-last` or a CIDR).
    #[arg(long)]
    pub range: Option<String>,
    /// Isolated mode: the /22 (or other block) in 169.254.0.0/16 to use
    /// instead of one derived from the host group name.
    #[arg(long)]
    pub isolated_range: Option<String>,
    /// Static VM address to allocate from (repeatable).
    #[arg(long = "address")]
    pub addresses: Vec<String>,
    /// Destinations VMs may reach, CIDR or IP with an optional :PORT
    /// (repeatable); everything else is dropped.
    #[arg(long)]
    pub allow: Vec<String>,
    /// Destinations VMs may not reach, CIDR or IP with an optional :PORT
    /// (repeatable).
    #[arg(long)]
    pub drop: Vec<String>,
    /// Prefix of the TAP device names (default: the host group name).
    #[arg(long)]
    pub tap_prefix: Option<String>,
    /// Macvtap mode: the host interface to attach to (default: the one with
    /// the default route).
    #[arg(long)]
    pub parent: Option<String>,
    /// Root filesystem image.
    #[arg(long)]
    pub image: Option<String>,
    /// API TCP port.
    #[arg(long, default_value_t = 8080)]
    pub api_port: u16,
    /// API bind address, or a Unix socket path.
    #[arg(long, default_value = "127.0.0.1")]
    pub api_bind: String,
    /// Require the bearer token (default: on for TCP, off for a Unix socket).
    #[arg(long, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub api_auth: Option<bool>,
    /// Serve the API on this Unix socket instead of TCP.
    #[arg(long)]
    pub socket: Option<String>,
    /// SSH public key, or a path to a .pub file (repeatable).
    #[arg(long = "ssh-key")]
    pub ssh_keys: Vec<String>,
    /// Import SSH keys from this GitHub user.
    #[arg(long, alias = "import-user", value_name = "USER")]
    pub github: Option<String>,
    /// Add the public keys found in ~/.ssh/*.pub.
    #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub find_ssh_keys: bool,
    /// Userdata script run on each VM's first boot; its contents are put
    /// in the config.
    #[arg(long)]
    pub userdata_file: Option<PathBuf>,
    /// Keep the `count` VMs and their disks across daemon restarts
    /// (default true); false recreates them at each start.
    #[arg(long, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub persistent: Option<bool>,
    /// DNS server for the VMs (repeatable; default 8.8.8.8 and 1.1.1.1).
    #[arg(long = "dns", value_name = "IP")]
    pub dns: Vec<String>,
    /// Shut VMs down cleanly when the daemon stops (false: stop them at once).
    #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub graceful_shutdown: bool,
    /// How long a graceful shutdown may take (Go duration, e.g. 90s).
    #[arg(long)]
    pub shutdown_timeout: Option<String>,
    /// Run the egress proxy for the group in the daemon (with a generated
    /// CA). Best with `--net isolated --drop 0.0.0.0/0`; the guest proxy
    /// helper's DNS stub also needs `--dns 127.0.0.1`.
    #[arg(long)]
    pub proxy: bool,
    /// Proxy listen address, or ADDRESS/PREFIX (default 192.168.222.1).
    #[arg(long, requires = "proxy")]
    pub proxy_bind: Option<String>,
    /// Range the proxy never connects to (repeatable; default: private and
    /// link-local ranges and the host's own subnets).
    #[arg(long = "proxy-deny-cidr", value_name = "CIDR", requires = "proxy")]
    pub proxy_deny_cidrs: Vec<String>,
    /// strict or audit.
    #[arg(long, requires = "proxy")]
    pub proxy_mode: Option<String>,

    /// Not supported: DicerVM always uses devmapper.
    #[arg(long, hide = true)]
    pub storage: Option<String>,
    /// Root disk size, e.g. 25G (default: the devmapper pool's
    /// base_image_size). Disks cannot be smaller than that.
    #[arg(long)]
    pub storage_size: Option<String>,
    /// Not supported.
    #[arg(long, hide = true)]
    pub min: bool,
    /// Not supported.
    #[arg(long, hide = true)]
    pub ca: bool,
}

#[derive(Serialize)]
struct File {
    config: ConfigOut,
}

#[derive(Serialize)]
struct ConfigOut {
    host_groups: Vec<GroupOut>,
    image: String,
    hypervisor: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    graceful_shutdown: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    shutdown_timeout: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    github_user: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ssh_keys: Vec<String>,
    api: ApiOut,
}

#[derive(Serialize)]
struct GroupOut {
    name: String,
    count: u32,
    vcpu: u32,
    ram_gb: u64,
    #[serde(skip_serializing_if = "Option::is_none")]
    storage_size: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    persistent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    userdata: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    dns_servers: Vec<String>,
    network: NetOut,
    #[serde(skip_serializing_if = "Option::is_none")]
    ca: Option<CaOut>,
    #[serde(skip_serializing_if = "Option::is_none")]
    proxy: Option<ProxyOut>,
}

#[derive(Serialize)]
struct CaOut {
    generate: bool,
}

#[derive(Serialize, Default)]
struct ProxyOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    bind: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    deny_cidrs: Option<Vec<String>>,
}

#[derive(Serialize, Default)]
struct NetOut {
    #[serde(skip_serializing_if = "Option::is_none")]
    mode: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    bridge: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tap_prefix: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    gateway: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    range: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    addresses: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    allow: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    drop: Vec<String>,
}

#[derive(Serialize)]
struct ApiOut {
    port: u16,
    bind_address: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    socket: Option<String>,
    auth: AuthOut,
}

#[derive(Serialize)]
struct AuthOut {
    enabled: bool,
}

/// `br<group>0`, with the group name cut so it fits in an interface name.
pub fn default_bridge(group: &str) -> String {
    let room = IFNAMSIZ_MAX - 3;
    let cut = group.len().min(room);
    format!("br{}0", &group[..cut])
}

/// The host group name, cut to the longest TAP prefix allowed.
pub fn default_tap_prefix(group: &str) -> String {
    group[..group.len().min(MAX_TAP_PREFIX)].to_string()
}

/// `--cidr` to a gateway: a network address (`10.0.0.0/24`) means its first
/// host, any other address is the gateway itself.
pub fn gateway_for(cidr: &str) -> anyhow::Result<Ipv4Net> {
    let net: Ipv4Net = cidr
        .trim()
        .parse()
        .with_context(|| format!("--cidr {cidr:?}: want a CIDR such as 192.168.137.0/24"))?;
    if net.prefix_len() > 30 {
        bail!("--cidr {cidr}: the subnet is too small for VMs");
    }
    if net.addr() == net.network() {
        let gw = Ipv4Addr::from(u32::from(net.network()) + 1);
        Ok(Ipv4Net::new(gw, net.prefix_len())?)
    } else if net.addr() == net.broadcast() {
        bail!("--cidr {cidr}: the gateway cannot be the broadcast address")
    } else {
        Ok(net)
    }
}

fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(p)
}

fn looks_like_key(s: &str) -> bool {
    let s = s.trim_start();
    ["ssh-", "ecdsa-", "sk-ssh-", "sk-ecdsa-"]
        .iter()
        .any(|p| s.starts_with(p))
}

/// Public keys from a `.pub` file (or an authorized_keys-style file).
fn keys_from_file(path: &std::path::Path) -> anyhow::Result<Vec<String>> {
    let text = std::fs::read_to_string(path)
        .with_context(|| format!("read SSH key {}", path.display()))?;
    let keys: Vec<String> = text
        .lines()
        .map(str::trim)
        .filter(|l| looks_like_key(l))
        .map(String::from)
        .collect();
    if keys.is_empty() {
        bail!("{} holds no SSH public key", path.display());
    }
    Ok(keys)
}

/// `~/.ssh/*.pub`, sorted by file name. Unreadable files are skipped.
fn find_ssh_keys() -> Vec<String> {
    let Some(home) = std::env::var_os("HOME") else {
        return vec![];
    };
    let dir = PathBuf::from(home).join(".ssh");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return vec![];
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(|e| e.ok())
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "pub") && p.is_file())
        .collect();
    files.sort();
    files
        .iter()
        .filter_map(|p| keys_from_file(p).ok())
        .flatten()
        .collect()
}

fn check_group_name(name: &str) -> anyhow::Result<()> {
    if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("invalid host group name {name:?}: use letters, digits and '-'");
    }
    Ok(())
}

/// Build the YAML for `a`. `found_keys` stands in for `~/.ssh/*.pub` (it is
/// only used with `--find-ssh-keys`).
pub fn render(a: &NewArgs, found_keys: Vec<String>) -> anyhow::Result<String> {
    if let Some(s) = &a.storage
        && s != "devmapper"
    {
        bail!(
            "--storage {s} is not supported: DicerVM keeps VM disks in containerd's devmapper \
             snapshotter (set it up with scripts/setup-devmapper.sh)"
        );
    }
    if let Some(s) = &a.storage_size {
        dicerd::config::parse_size(s).context("--storage-size")?;
    }
    if a.min {
        bail!(
            "--min is not supported: there is no minimal DicerVM image yet; pass --image instead"
        );
    }
    if a.ca {
        bail!("--ca is not supported by DicerVM");
    }
    let group = a.hostgroup.trim();
    check_group_name(group)?;
    if a.cpu == 0 {
        bail!("--cpu must be at least 1");
    }
    if a.ram == 0 {
        bail!("--ram must be at least 1 (GiB)");
    }

    let tap_prefix = match &a.tap_prefix {
        Some(p) if p.is_empty() || p.len() > MAX_TAP_PREFIX => {
            bail!("--tap-prefix must be 1 to {MAX_TAP_PREFIX} characters")
        }
        Some(p) => p.clone(),
        None => default_tap_prefix(group),
    };
    let addresses = a
        .addresses
        .iter()
        .map(|s| {
            // `addresses:` takes bare addresses; accept `ip/prefix` too.
            let ip = s.split('/').next().unwrap_or("").trim();
            ip.parse::<Ipv4Addr>()
                .map(|ip| ip.to_string())
                .with_context(|| format!("--address {s:?} is not an IPv4 address"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;
    for c in a.allow.iter().chain(&a.drop) {
        parse_rule(c).map_err(|_| {
            anyhow::anyhow!("{c:?} is not a CIDR or IPv4 address, optionally with :PORT")
        })?;
    }
    let check_range = |r: &str, flag: &str| -> anyhow::Result<String> {
        parse_range(r).map_err(|e| anyhow::anyhow!("{flag} {r:?}: {}", e.0))?;
        Ok(r.trim().to_string())
    };

    let mut net = NetOut {
        allow: a.allow.clone(),
        drop: a.drop.clone(),
        ..Default::default()
    };
    match a.net {
        NetMode::Bridge => {
            if a.isolated_range.is_some() {
                bail!(
                    "--isolated-range needs --net isolated; use --cidr and --range in bridge mode"
                );
            }
            if a.parent.is_some() {
                bail!("--parent needs --net macvtap");
            }
            net.bridge = Some(default_bridge(group));
            net.tap_prefix = Some(tap_prefix);
            net.gateway = Some(gateway_for(a.cidr.as_deref().unwrap_or(DEFAULT_CIDR))?.to_string());
            net.range = a
                .range
                .as_deref()
                .map(|r| check_range(r, "--range"))
                .transpose()?;
            net.addresses = addresses;
        }
        NetMode::Isolated => {
            if a.cidr.is_some() {
                bail!("--cidr is for bridge and macvtap networking; use --isolated-range");
            }
            if a.parent.is_some() {
                bail!("--parent needs --net macvtap");
            }
            if !addresses.is_empty() {
                bail!("--address is not supported with --net isolated");
            }
            if a.range.is_some() && a.isolated_range.is_some() {
                bail!("give --isolated-range or --range, not both");
            }
            net.mode = Some("isolated");
            net.tap_prefix = Some(tap_prefix);
            net.range = a
                .isolated_range
                .as_deref()
                .map(|r| check_range(r, "--isolated-range"))
                .or_else(|| a.range.as_deref().map(|r| check_range(r, "--range")))
                .transpose()?;
        }
        NetMode::Macvtap => {
            if a.isolated_range.is_some() {
                bail!("--isolated-range needs --net isolated");
            }
            net.mode = Some("macvtap");
            net.parent = a.parent.clone();
            net.tap_prefix = a.tap_prefix.clone();
            net.gateway = a
                .cidr
                .as_deref()
                .map(|c| gateway_for(c).map(|g| g.to_string()))
                .transpose()?;
            net.range = a
                .range
                .as_deref()
                .map(|r| check_range(r, "--range"))
                .transpose()?;
            net.addresses = addresses;
        }
    }

    let userdata = match &a.userdata_file {
        Some(p) => Some(
            std::fs::read_to_string(p)
                .with_context(|| format!("read userdata file {}", p.display()))?,
        ),
        None => None,
    };

    let mut ssh_keys = Vec::new();
    for k in &a.ssh_keys {
        if looks_like_key(k) {
            ssh_keys.push(k.trim().to_string());
        } else {
            ssh_keys.extend(keys_from_file(&expand_home(k))?);
        }
    }
    if a.find_ssh_keys {
        ssh_keys.extend(found_keys);
    }
    let mut seen = std::collections::HashSet::new();
    ssh_keys.retain(|k| seen.insert(k.clone()));

    let dns_servers = a
        .dns
        .iter()
        .map(|d| {
            d.trim()
                .parse::<Ipv4Addr>()
                .map(|ip| ip.to_string())
                .with_context(|| format!("--dns {d:?} is not an IPv4 address"))
        })
        .collect::<anyhow::Result<Vec<_>>>()?;

    if let Some(t) = &a.shutdown_timeout {
        dicer_types::duration::parse_go_duration(t).map_err(|_| {
            anyhow::anyhow!("--shutdown-timeout {t:?}: want a duration such as 90s")
        })?;
    }

    let socket = a.socket.clone().filter(|s| !s.is_empty());
    let unix = socket.is_some() || a.api_bind.starts_with('/') || a.api_bind.starts_with('.');
    let file = File {
        config: ConfigOut {
            host_groups: vec![GroupOut {
                name: group.to_string(),
                count: a.count,
                vcpu: a.cpu,
                ram_gb: a.ram,
                storage_size: a.storage_size.as_ref().map(|s| s.trim().to_string()),
                persistent: a.persistent,
                userdata,
                dns_servers,
                network: net,
                ca: a.proxy.then_some(CaOut { generate: true }),
                proxy: a.proxy.then(|| ProxyOut {
                    bind: a.proxy_bind.clone(),
                    mode: a.proxy_mode.clone(),
                    deny_cidrs: (!a.proxy_deny_cidrs.is_empty())
                        .then(|| a.proxy_deny_cidrs.clone()),
                }),
            }],
            image: a.image.clone().unwrap_or_else(|| default_image().into()),
            hypervisor: "firecracker",
            graceful_shutdown: (!a.graceful_shutdown).then_some(false),
            shutdown_timeout: a.shutdown_timeout.clone(),
            github_user: a.github.clone().filter(|g| !g.is_empty()),
            ssh_keys,
            api: ApiOut {
                port: a.api_port,
                bind_address: a.api_bind.clone(),
                socket,
                auth: AuthOut {
                    enabled: a.api_auth.unwrap_or(!unix),
                },
            },
        },
    };
    Ok(serde_norway::to_string(&file)?)
}

pub fn run(a: &NewArgs) -> anyhow::Result<i32> {
    let keys = if a.find_ssh_keys {
        find_ssh_keys()
    } else {
        vec![]
    };
    let yaml = render(a, keys)?;
    // Check that the daemon will accept what was generated.
    dicerd::config::Config::parse(&yaml).context("the generated config does not validate")?;
    print!("{yaml}");
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use clap::Parser;
    use dicer_net::Mode;

    #[derive(Parser)]
    struct T {
        #[command(flatten)]
        a: NewArgs,
    }

    fn args(argv: &[&str]) -> NewArgs {
        let mut v = vec!["new"];
        v.extend_from_slice(argv);
        T::try_parse_from(v).unwrap().a
    }

    fn load(yaml: &str) -> dicerd::config::Config {
        // Round-trip through a file, the way `dicer up` reads it.
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("dicer.yaml");
        std::fs::write(&p, yaml).unwrap();
        dicerd::config::Config::load(&p).unwrap()
    }

    #[test]
    fn defaults_round_trip() {
        let yaml = render(&args(&["sbox"]), vec!["ssh-ed25519 AAAA me@host".into()]).unwrap();
        let cfg = load(&yaml);
        let g = &cfg.host_groups[0];
        assert_eq!(g.name, "sbox");
        assert_eq!(g.count, 1);
        assert_eq!(g.vcpu, 2);
        assert_eq!(g.ram_bytes(), 4 << 30);
        assert_eq!(g.persistent, None);
        assert!(g.dns_servers.is_empty());
        let spec = g.network_spec().unwrap();
        assert_eq!(spec.mode, Mode::Bridge);
        assert_eq!(spec.bridge, "brsbox0");
        assert_eq!(spec.tap_prefix, "sbox");
        assert_eq!(spec.gateway, Some("192.168.137.1/24".parse().unwrap()));
        assert_eq!(cfg.image, default_image());
        assert_eq!(cfg.hypervisor, "firecracker");
        assert!(cfg.graceful_shutdown);
        assert_eq!(cfg.ssh_keys, vec!["ssh-ed25519 AAAA me@host"]);
        assert_eq!(cfg.api.port, 8080);
        assert_eq!(cfg.api.bind_address, "127.0.0.1");
        assert!(cfg.api.auth.enabled);
        assert!(cfg.unknown.is_empty(), "{:?}", cfg.unknown);
        assert!(!yaml.contains("graceful_shutdown"));
    }

    #[test]
    fn bridge_flags_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let ud = dir.path().join("setup.sh");
        std::fs::write(&ud, "#!/bin/bash\necho 'hi: there'\n").unwrap();
        let key = dir.path().join("k.pub");
        std::fs::write(&key, "ssh-rsa BBBB a@b\n").unwrap();
        let yaml = render(
            &args(&[
                "adm",
                "--count=0",
                "--vcpu",
                "4",
                "--ram",
                "8",
                "--cidr",
                "10.81.0.0/24",
                "--range=10.81.0.10-10.81.0.20",
                "--address",
                "10.81.0.5/24",
                "--address=10.81.0.6",
                "--drop",
                "192.168.1.0/24",
                "--allow=0.0.0.0/0",
                "--tap-prefix",
                "admtap",
                "--image",
                "example.com/img:1",
                "--api-port",
                "18081",
                "--api-bind",
                "0.0.0.0",
                "--ssh-key",
                key.to_str().unwrap(),
                "--ssh-key",
                "ssh-ed25519 CCCC x@y",
                "--github",
                "octocat",
                "--find-ssh-keys=false",
                "--userdata-file",
                ud.to_str().unwrap(),
                "--persistent",
                "--dns",
                "127.0.0.1",
                "--dns=9.9.9.9",
                "--graceful-shutdown=false",
                "--shutdown-timeout",
                "90s",
            ]),
            vec!["ssh-ed25519 NOT@USED".into()],
        )
        .unwrap();
        let cfg = load(&yaml);
        let g = &cfg.host_groups[0];
        assert_eq!((g.count, g.vcpu, g.ram_bytes()), (0, 4, 8 << 30));
        assert_eq!(g.persistent, Some(true));
        assert_eq!(g.dns_servers, vec!["127.0.0.1", "9.9.9.9"]);
        assert_eq!(g.userdata().unwrap(), "#!/bin/bash\necho 'hi: there'\n");
        let spec = g.network_spec().unwrap();
        assert_eq!(spec.bridge, "bradm0");
        assert_eq!(spec.tap_prefix, "admtap");
        assert_eq!(spec.gateway, Some("10.81.0.1/24".parse().unwrap()));
        assert_eq!(
            spec.range,
            Some(("10.81.0.10".parse().unwrap(), "10.81.0.20".parse().unwrap()))
        );
        assert_eq!(
            spec.addresses,
            vec![Ipv4Addr::new(10, 81, 0, 5), Ipv4Addr::new(10, 81, 0, 6)]
        );
        assert_eq!(spec.drop, vec!["192.168.1.0/24".parse().unwrap()]);
        assert_eq!(spec.allow, vec!["0.0.0.0/0".parse().unwrap()]);
        assert_eq!(cfg.image, "example.com/img:1");
        assert!(!cfg.graceful_shutdown);
        assert_eq!(cfg.github_user, "octocat");
        assert_eq!(
            cfg.ssh_keys,
            vec!["ssh-rsa BBBB a@b", "ssh-ed25519 CCCC x@y"]
        );
        assert_eq!(cfg.api.port, 18081);
        assert_eq!(cfg.api.bind_address, "0.0.0.0");
        assert!(cfg.api.auth.enabled);
        assert_eq!(cfg.shutdown_timeout(), std::time::Duration::from_secs(90));
    }

    #[test]
    fn isolated_and_socket_round_trip() {
        let yaml = render(
            &args(&[
                "sandbox",
                "--net=isolated",
                "--isolated-range",
                "169.254.100.0/22",
                "--drop",
                "192.168.1.0/24",
                "--allow=192.168.222.1:3128",
                "--allow=192.168.222.1:3129",
                "--socket",
                "/run/dicer/sandbox.sock",
                "--find-ssh-keys=false",
            ]),
            vec![],
        )
        .unwrap();
        let cfg = load(&yaml);
        let spec = cfg.host_groups[0].network_spec().unwrap();
        assert_eq!(spec.mode, Mode::Isolated);
        assert_eq!(
            spec.allow,
            vec![
                "192.168.222.1:3128".parse().unwrap(),
                "192.168.222.1:3129".parse().unwrap()
            ]
        );
        assert_eq!(spec.subnet().unwrap(), "169.254.100.0/22".parse().unwrap());
        assert_eq!(cfg.api.socket, "/run/dicer/sandbox.sock");
        assert!(!cfg.api.auth.enabled);
        assert!(!yaml.contains("bridge:"));
        assert!(!yaml.contains("ssh_keys"));

        // A socket path given as the bind address also turns auth off, and
        // --api-auth wins over the default.
        let yaml = render(&args(&["s", "--api-bind", "./dicer.sock"]), vec![]).unwrap();
        assert!(!load(&yaml).api.auth.enabled);
        let yaml = render(&args(&["s", "--socket", "x.sock", "--api-auth"]), vec![]).unwrap();
        assert!(load(&yaml).api.auth.enabled);
        let yaml = render(&args(&["s", "--api-auth=false"]), vec![]).unwrap();
        assert!(!load(&yaml).api.auth.enabled);
    }

    #[test]
    fn proxy_is_emitted() {
        let yaml = render(
            &args(&[
                "sbox",
                "--net=isolated",
                "--drop=0.0.0.0/0",
                "--proxy",
                "--find-ssh-keys=false",
            ]),
            vec![],
        )
        .unwrap();
        let cfg = load(&yaml);
        let g = &cfg.host_groups[0];
        assert!(g.ca.generate);
        assert_eq!(g.proxy, Some(dicerd::config::ProxyConfig::default()));
        assert_eq!(
            g.network_spec().unwrap().allow,
            vec![
                "192.168.222.1:3128".parse().unwrap(),
                "192.168.222.1:3129".parse().unwrap()
            ]
        );

        let yaml = render(
            &args(&[
                "sbox",
                "--proxy",
                "--proxy-bind=192.168.230.1/24",
                "--proxy-deny-cidr=10.0.0.0/8",
                "--proxy-mode=audit",
            ]),
            vec![],
        )
        .unwrap();
        let p = load(&yaml).host_groups[0].proxy.clone().unwrap();
        assert_eq!(p.bind, "192.168.230.1/24");
        assert_eq!(p.mode, "audit");
        assert_eq!(p.deny_cidrs, Some(vec!["10.0.0.0/8".to_string()]));

        assert!(!render(&args(&["sbox"]), vec![]).unwrap().contains("proxy"));
        assert!(T::try_parse_from(["new", "sbox", "--proxy-bind=1.2.3.4"]).is_err());
    }

    #[test]
    fn macvtap_is_emitted() {
        let yaml = render(
            &args(&[
                "lan",
                "--net",
                "macvtap",
                "--parent=eth1",
                "--cidr",
                "192.168.1.1/24",
                "--address",
                "192.168.1.50",
            ]),
            vec![],
        )
        .unwrap();
        let v: serde_norway::Value = serde_norway::from_str(&yaml).unwrap();
        let n = &v["config"]["host_groups"][0]["network"];
        assert_eq!(n["mode"].as_str(), Some("macvtap"));
        assert_eq!(n["parent"].as_str(), Some("eth1"));
        assert_eq!(n["gateway"].as_str(), Some("192.168.1.1/24"));
        assert_eq!(n["addresses"][0].as_str(), Some("192.168.1.50"));
        assert!(n.get("bridge").is_none());
    }

    #[test]
    fn names_fit() {
        assert_eq!(default_bridge("sbox"), "brsbox0");
        assert_eq!(default_bridge("a-very-long-group-name"), "bra-very-long-0");
        assert_eq!(default_bridge("a-very-long-group-name").len(), 15);
        assert_eq!(
            default_tap_prefix("a-very-long-group-name"),
            "a-very-long-gr"
        );
        let yaml = render(&args(&["a-very-long-group-name"]), vec![]).unwrap();
        load(&yaml);
    }

    #[test]
    fn gateways() {
        assert_eq!(
            gateway_for("192.168.140.0/24").unwrap().to_string(),
            "192.168.140.1/24"
        );
        assert_eq!(
            gateway_for("192.168.1.1/24").unwrap().to_string(),
            "192.168.1.1/24"
        );
        assert_eq!(
            gateway_for("10.0.0.0/16").unwrap().to_string(),
            "10.0.0.1/16"
        );
        assert!(gateway_for("10.0.0.255/24").is_err());
        assert!(gateway_for("10.0.0.0/31").is_err());
        assert!(gateway_for("nope").is_err());
    }

    #[test]
    fn rejects_unsupported_and_bad_flags() {
        for argv in [
            &["g", "--storage", "image"][..],
            &["g", "--storage=zfs"],
            &["g", "--storage-size", "lots"],
            &["g", "--min"],
            &["g", "--ca"],
            &["bad_name"],
            &["g", "--net", "isolated", "--cidr", "10.0.0.0/24"],
            &["g", "--isolated-range", "169.254.100.0/22"],
            &["g", "--allow", "192.168.222.1:0"],
            &["g", "--drop", "example.com:80"],
            &["g", "--range", "10.0.0.9-10.0.0.1"],
            &["g", "--address", "nope"],
            &["g", "--tap-prefix", "fifteen-chars-x"],
            &["g", "--shutdown-timeout", "soon"],
            &["g", "--ssh-key", "/nonexistent/key.pub"],
            &["g", "--dns", "dns.google"],
        ] {
            assert!(render(&args(argv), vec![]).is_err(), "{argv:?}");
        }
        let yaml = render(&args(&["g", "--persistent=false"]), vec![]).unwrap();
        assert_eq!(load(&yaml).host_groups[0].persistent, Some(false));
        // devmapper is what DicerVM uses anyway.
        render(&args(&["g", "--storage", "devmapper"]), vec![]).unwrap();
        let y = render(&args(&["g", "--storage-size", "25G"]), vec![]).unwrap();
        let cfg = dicerd::config::Config::parse(&y).unwrap();
        assert_eq!(cfg.host_groups[0].storage_size_bytes().unwrap(), 25 << 30);
    }
}
