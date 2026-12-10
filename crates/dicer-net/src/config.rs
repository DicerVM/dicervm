//! The `network:` block of a host group in the YAML config, and its
//! conversion into a [`NetworkSpec`].

use std::net::Ipv4Addr;

use ipnet::Ipv4Net;
use serde::{Deserialize, Serialize};

use crate::{Mode, NetworkSpec};

pub const DEFAULT_BRIDGE: &str = "brvm0";
pub const DEFAULT_TAP_PREFIX: &str = "vm";
pub const DEFAULT_GATEWAY: &str = "192.168.137.1/24";
/// SlicerVM limits `tap_prefix` to 14 characters.
pub const MAX_TAP_PREFIX: usize = 14;

/// The host group's `network:` block, as written in the config file.
///
/// Every field is optional; empty strings mean "use the default".
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct NetworkConfig {
    /// `""` or `"bridge"` for bridge mode, `"isolated"` for isolated mode,
    /// `"macvtap"` for VMs directly on the parent interface's LAN.
    pub mode: String,
    /// Macvtap mode: the host interface VMs attach to; empty means the
    /// interface of the default route.
    pub parent: String,
    pub bridge: String,
    pub tap_prefix: String,
    /// Gateway with prefix, e.g. `192.168.137.1/24`.
    pub gateway: String,
    /// `"<first>-<last>"`, or a CIDR (`169.254.100.0/22`).
    pub range: String,
    pub addresses: Vec<String>,
    pub drop: Vec<String>,
    pub allow: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("network config: {0}")]
pub struct ConfigError(pub String);

fn err(msg: impl Into<String>) -> ConfigError {
    ConfigError(msg.into())
}

/// Parses `"a.b.c.d-e.f.g.h"` or a CIDR into an inclusive range.
pub fn parse_range(s: &str) -> Result<(Ipv4Addr, Ipv4Addr), ConfigError> {
    let s = s.trim();
    if let Some((a, b)) = s.split_once('-') {
        let a: Ipv4Addr = a
            .trim()
            .parse()
            .map_err(|_| err(format!("bad range start in {s:?}")))?;
        let b: Ipv4Addr = b
            .trim()
            .parse()
            .map_err(|_| err(format!("bad range end in {s:?}")))?;
        if u32::from(a) > u32::from(b) {
            return Err(err(format!("range {s:?} ends before it starts")));
        }
        Ok((a, b))
    } else {
        let net: Ipv4Net = s.parse().map_err(|_| err(format!("bad range {s:?}")))?;
        Ok((net.network(), net.broadcast()))
    }
}

/// Parses a CIDR; a bare address means a /32.
pub fn parse_cidr(s: &str) -> Result<Ipv4Net, ConfigError> {
    let s = s.trim();
    if let Ok(net) = s.parse::<Ipv4Net>() {
        return Ok(net.trunc());
    }
    s.parse::<Ipv4Addr>()
        .map(Ipv4Net::from)
        .map_err(|_| err(format!("bad CIDR {s:?}")))
}

pub fn parse_cidrs(list: &[String]) -> Result<Vec<Ipv4Net>, ConfigError> {
    list.iter().map(|s| parse_cidr(s)).collect()
}

/// One `allow`/`drop` entry: a destination network and, optionally, a
/// destination port (matched for both TCP and UDP).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct NetRule {
    pub net: Ipv4Net,
    pub port: Option<u16>,
}

impl NetRule {
    /// A rule for the whole network, any port.
    pub fn net(net: Ipv4Net) -> Self {
        NetRule {
            net: net.trunc(),
            port: None,
        }
    }

    /// How narrow the rule is: longer prefixes first; at the same prefix, a
    /// rule with a port is narrower than one without.
    pub fn specificity(&self) -> (u8, bool) {
        (self.net.prefix_len(), self.port.is_some())
    }
}

impl From<Ipv4Net> for NetRule {
    fn from(net: Ipv4Net) -> Self {
        NetRule::net(net)
    }
}

impl std::fmt::Display for NetRule {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self.port {
            Some(p) => write!(f, "{}:{p}", self.net),
            None => write!(f, "{}", self.net),
        }
    }
}

impl std::str::FromStr for NetRule {
    type Err = ConfigError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        parse_rule(s)
    }
}

/// Parses an `allow`/`drop` entry: `CIDR`, `IP`, `IP:PORT` or `CIDR:PORT`.
pub fn parse_rule(s: &str) -> Result<NetRule, ConfigError> {
    let s = s.trim();
    let (addr, port) = match s.rsplit_once(':') {
        Some((addr, port)) => {
            let port: u16 = port
                .trim()
                .parse()
                .ok()
                .filter(|p| *p != 0)
                .ok_or_else(|| err(format!("bad port in {s:?}")))?;
            (addr, Some(port))
        }
        None => (s, None),
    };
    let net = parse_cidr(addr).map_err(|_| {
        err(format!(
            "bad rule {s:?} (want CIDR, IP, IP:PORT or CIDR:PORT)"
        ))
    })?;
    Ok(NetRule { net, port })
}

pub fn parse_rules(list: &[String]) -> Result<Vec<NetRule>, ConfigError> {
    list.iter().map(|s| parse_rule(s)).collect()
}

/// Number of addresses in the default macvtap pool.
pub const MACVTAP_POOL_SIZE: u32 = 35;

/// The default macvtap pool: the last [`MACVTAP_POOL_SIZE`] host addresses
/// of the gateway's subnet (`.220`-`.254` of a /24), or the whole subnet
/// when it is smaller.
pub fn macvtap_default_range(gateway: Ipv4Net) -> (Ipv4Addr, Ipv4Addr) {
    let net = gateway.trunc();
    let first_host = u32::from(net.network()).saturating_add(1);
    let last_host = u32::from(net.broadcast()).saturating_sub(1).max(first_host);
    let start = last_host
        .saturating_sub(MACVTAP_POOL_SIZE - 1)
        .max(first_host);
    (Ipv4Addr::from(start), Ipv4Addr::from(last_host))
}

impl NetworkSpec {
    /// Resolves a group's config block. `dns_servers` is the host group's
    /// `dns_servers` list; empty means the defaults (8.8.8.8, 1.1.1.1).
    pub fn from_config(
        group: &str,
        cfg: &NetworkConfig,
        dns_servers: &[String],
    ) -> Result<Self, ConfigError> {
        let mode = match cfg.mode.trim() {
            "" | "bridge" => Mode::Bridge,
            "isolated" => Mode::Isolated,
            "macvtap" => Mode::Macvtap,
            other => return Err(err(format!("unknown mode {other:?}"))),
        };
        let or = |v: &str, d: &str| {
            if v.trim().is_empty() {
                d.to_string()
            } else {
                v.trim().to_string()
            }
        };
        let bridge = or(&cfg.bridge, DEFAULT_BRIDGE);
        if bridge.len() > crate::IFNAMSIZ_MAX {
            return Err(err(format!(
                "bridge name {bridge:?} is longer than 15 bytes"
            )));
        }
        let tap_prefix = or(&cfg.tap_prefix, DEFAULT_TAP_PREFIX);
        if tap_prefix.len() > MAX_TAP_PREFIX {
            return Err(err(format!(
                "tap_prefix {tap_prefix:?} is longer than {MAX_TAP_PREFIX} characters"
            )));
        }
        if tap_prefix.contains(['/', ' ', ':']) {
            return Err(err(format!(
                "tap_prefix {tap_prefix:?} has invalid characters"
            )));
        }
        let gateway = match mode {
            Mode::Bridge => {
                let g = or(&cfg.gateway, DEFAULT_GATEWAY);
                Some(
                    g.parse::<Ipv4Net>().map_err(|_| {
                        err(format!("bad gateway {g:?} (want e.g. 192.168.137.1/24)"))
                    })?,
                )
            }
            Mode::Macvtap => {
                let g = cfg.gateway.trim();
                if g.is_empty() {
                    return Err(err(
                        "macvtap mode needs a gateway (e.g. 192.168.1.1/24): DHCP mode is not supported",
                    ));
                }
                Some(
                    g.parse::<Ipv4Net>().map_err(|_| {
                        err(format!("bad gateway {g:?} (want e.g. 192.168.1.1/24)"))
                    })?,
                )
            }
            Mode::Isolated => None,
        };
        let mut range = match cfg.range.trim() {
            "" => None,
            r => Some(parse_range(r)?),
        };
        if mode == Mode::Macvtap
            && range.is_none()
            && cfg.addresses.is_empty()
            && let Some(gw) = gateway
        {
            range = Some(macvtap_default_range(gw));
        }
        let parent = cfg.parent.trim().to_string();
        if parent.len() > crate::IFNAMSIZ_MAX || parent.contains(['/', ' ', ':']) {
            return Err(err(format!("invalid parent interface {parent:?}")));
        }
        let addresses = cfg
            .addresses
            .iter()
            .map(|a| {
                a.trim()
                    .parse()
                    .map_err(|_| err(format!("bad address {a:?}")))
            })
            .collect::<Result<_, _>>()?;
        let dns_servers = dns_servers
            .iter()
            .map(|a| {
                a.trim()
                    .parse()
                    .map_err(|_| err(format!("bad DNS server {a:?}")))
            })
            .collect::<Result<_, _>>()?;
        Ok(NetworkSpec {
            group: group.to_string(),
            mode,
            parent,
            bridge,
            tap_prefix,
            gateway,
            range,
            addresses,
            allow: parse_rules(&cfg.allow)?,
            drop: parse_rules(&cfg.drop)?,
            dns_servers,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults() {
        let spec = NetworkSpec::from_config("sbox", &NetworkConfig::default(), &[]).unwrap();
        assert_eq!(spec.mode, Mode::Bridge);
        assert_eq!(spec.bridge, "brvm0");
        assert_eq!(spec.tap_prefix, "vm");
        assert_eq!(spec.gateway, Some("192.168.137.1/24".parse().unwrap()));
        assert_eq!(spec.range, None);
        assert!(spec.dns_servers.is_empty());
        assert_eq!(
            spec.effective_dns(),
            vec![Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::new(1, 1, 1, 1)]
        );
    }

    #[test]
    fn full_config_from_json() {
        let cfg: NetworkConfig = serde_json::from_value(serde_json::json!({
            "mode": "bridge",
            "bridge": "brsbox0",
            "tap_prefix": "sbox",
            "gateway": "10.10.0.1/16",
            "range": "10.10.0.10 - 10.10.0.50",
            "addresses": ["10.10.0.7"],
            "drop": ["10.0.0.0/8", "192.168.1.5"],
            "allow": []
        }))
        .unwrap();
        let spec = NetworkSpec::from_config("sbox", &cfg, &["9.9.9.9".into()]).unwrap();
        assert_eq!(spec.bridge, "brsbox0");
        assert_eq!(spec.gateway, Some("10.10.0.1/16".parse().unwrap()));
        assert_eq!(
            spec.range,
            Some(("10.10.0.10".parse().unwrap(), "10.10.0.50".parse().unwrap()))
        );
        assert_eq!(spec.addresses, vec![Ipv4Addr::new(10, 10, 0, 7)]);
        assert_eq!(
            spec.drop,
            vec![
                "10.0.0.0/8".parse().unwrap(),
                "192.168.1.5/32".parse().unwrap()
            ]
        );
        assert_eq!(spec.dns_servers, vec![Ipv4Addr::new(9, 9, 9, 9)]);
    }

    #[test]
    fn isolated_config() {
        let cfg = NetworkConfig {
            mode: "isolated".into(),
            range: "169.254.100.0/22".into(),
            allow: vec!["1.1.1.0/24".into()],
            gateway: "garbage is ignored in isolated mode".into(),
            ..Default::default()
        };
        let spec = NetworkSpec::from_config("iso", &cfg, &[]).unwrap();
        assert_eq!(spec.mode, Mode::Isolated);
        assert_eq!(spec.gateway, None);
        assert_eq!(
            spec.range,
            Some((
                "169.254.100.0".parse().unwrap(),
                "169.254.103.255".parse().unwrap()
            ))
        );
        assert_eq!(spec.subnet().unwrap(), "169.254.100.0/22".parse().unwrap());
    }

    #[test]
    fn macvtap_config() {
        let cfg = NetworkConfig {
            mode: "macvtap".into(),
            gateway: "192.168.1.1/24".into(),
            ..Default::default()
        };
        let spec = NetworkSpec::from_config("lan", &cfg, &[]).unwrap();
        assert_eq!(spec.mode, Mode::Macvtap);
        assert_eq!(spec.parent, "");
        assert_eq!(
            spec.range,
            Some((
                "192.168.1.220".parse().unwrap(),
                "192.168.1.254".parse().unwrap()
            ))
        );
        assert_eq!(spec.subnet().unwrap(), "192.168.1.0/24".parse().unwrap());

        let cfg = NetworkConfig {
            mode: "macvtap".into(),
            parent: "eth1".into(),
            gateway: "10.0.0.1/16".into(),
            range: "10.0.5.1-10.0.5.9".into(),
            ..Default::default()
        };
        let spec = NetworkSpec::from_config("lan", &cfg, &[]).unwrap();
        assert_eq!(spec.parent, "eth1");
        assert_eq!(
            spec.range,
            Some(("10.0.5.1".parse().unwrap(), "10.0.5.9".parse().unwrap()))
        );
        // A static list leaves the range alone.
        let cfg = NetworkConfig {
            mode: "macvtap".into(),
            gateway: "192.168.1.1/24".into(),
            addresses: vec!["192.168.1.200".into()],
            ..Default::default()
        };
        let spec = NetworkSpec::from_config("lan", &cfg, &[]).unwrap();
        assert_eq!(spec.range, None);
    }

    #[test]
    fn macvtap_default_ranges() {
        let r = |g: &str| {
            let (a, b) = macvtap_default_range(g.parse().unwrap());
            (a.to_string(), b.to_string())
        };
        assert_eq!(
            r("192.168.1.1/24"),
            ("192.168.1.220".into(), "192.168.1.254".into())
        );
        assert_eq!(
            r("10.0.0.1/16"),
            ("10.0.255.220".into(), "10.0.255.254".into())
        );
        assert_eq!(r("10.0.0.1/27"), ("10.0.0.1".into(), "10.0.0.30".into()));
    }

    #[test]
    fn rejects_bad_values() {
        let bad = [
            NetworkConfig {
                mode: "macvtap".into(),
                ..Default::default()
            },
            NetworkConfig {
                mode: "macvtap".into(),
                gateway: "192.168.1.1/24".into(),
                parent: "way-too-long-interface".into(),
                ..Default::default()
            },
            NetworkConfig {
                mode: "vxlan".into(),
                ..Default::default()
            },
            NetworkConfig {
                tap_prefix: "fifteen-chars-x".into(),
                ..Default::default()
            },
            NetworkConfig {
                bridge: "a-very-long-bridge".into(),
                ..Default::default()
            },
            NetworkConfig {
                gateway: "192.168.137.1".into(),
                ..Default::default()
            },
            NetworkConfig {
                range: "10.0.0.9-10.0.0.1".into(),
                ..Default::default()
            },
            NetworkConfig {
                range: "nope".into(),
                ..Default::default()
            },
            NetworkConfig {
                addresses: vec!["1.2.3".into()],
                ..Default::default()
            },
            NetworkConfig {
                drop: vec!["10.0.0.0/33".into()],
                ..Default::default()
            },
            NetworkConfig {
                allow: vec!["10.0.0.1:0".into()],
                ..Default::default()
            },
            NetworkConfig {
                allow: vec!["10.0.0.1:65536".into()],
                ..Default::default()
            },
            NetworkConfig {
                allow: vec!["host:80".into()],
                ..Default::default()
            },
        ];
        for cfg in bad {
            assert!(NetworkSpec::from_config("g", &cfg, &[]).is_err(), "{cfg:?}");
        }
        assert!(NetworkSpec::from_config("g", &NetworkConfig::default(), &["x".into()]).is_err());
    }

    #[test]
    fn rules_with_ports() {
        let r = parse_rules(&[
            "192.168.222.1:3128".into(),
            " 10.1.2.3/8 : 443 ".into(),
            "0.0.0.0/0".into(),
            "1.2.3.4".into(),
        ])
        .unwrap();
        assert_eq!(
            r[0],
            NetRule {
                net: "192.168.222.1/32".parse().unwrap(),
                port: Some(3128)
            }
        );
        assert_eq!(r[0].to_string(), "192.168.222.1/32:3128");
        assert_eq!(r[1].to_string(), "10.0.0.0/8:443");
        assert_eq!(r[2], NetRule::net("0.0.0.0/0".parse().unwrap()));
        assert_eq!(r[3].to_string(), "1.2.3.4/32");
        // The display form parses back to the same rule.
        for rule in &r {
            assert_eq!(&rule.to_string().parse::<NetRule>().unwrap(), rule);
        }
        assert!(r[0].specificity() > r[3].specificity());
        assert!(r[3].specificity() > r[1].specificity());

        let cfg = NetworkConfig {
            mode: "isolated".into(),
            drop: vec!["0.0.0.0/0".into()],
            allow: vec!["192.168.222.1:3128".into(), "192.168.222.1:3129".into()],
            ..Default::default()
        };
        let spec = NetworkSpec::from_config("sbox", &cfg, &[]).unwrap();
        assert_eq!(spec.allow[1].port, Some(3129));
        assert_eq!(spec.drop[0].port, None);
    }

    #[test]
    fn cidr_parsing_truncates() {
        assert_eq!(
            parse_cidr("10.1.2.3/8").unwrap(),
            "10.0.0.0/8".parse().unwrap()
        );
        assert_eq!(
            parse_cidr(" 1.2.3.4 ").unwrap(),
            "1.2.3.4/32".parse().unwrap()
        );
    }
}
