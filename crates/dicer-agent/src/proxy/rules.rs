//! The nat OUTPUT rules that send the guest's outbound TCP (and, with DNS
//! enabled, its DNS queries) to the helper. Applied with `iptables`
//! (iptables-nft on Ubuntu), in a chain of their own, `DICER-PROXY`, that
//! `OUTPUT` jumps to.
//!
//! Only IPv4 is redirected: DicerVM guests get no IPv6 route, so IPv6
//! connections fail at once and clients fall back to IPv4.

use anyhow::{Context, bail};
use std::net::{IpAddr, Ipv4Addr};
use std::process::Command;

use super::config::{ProxyConfig, SOCKET_MARK};

pub const CHAIN: &str = "DICER-PROXY";

/// An IPv4 network as `addr/len`, with the host bits cleared.
pub fn network(addr: Ipv4Addr, prefix: u8) -> String {
    let mask = if prefix == 0 {
        0
    } else {
        u32::MAX << (32 - u32::from(prefix.min(32)))
    };
    format!("{}/{prefix}", Ipv4Addr::from(u32::from(addr) & mask))
}

/// The IPv4 networks of the guest's interfaces, loopback excluded.
pub fn local_networks() -> Vec<String> {
    let mut out = Vec::new();
    let Ok(addrs) = nix::ifaddrs::getifaddrs() else {
        return out;
    };
    for a in addrs {
        let (Some(addr), Some(mask)) = (a.address, a.netmask) else {
            continue;
        };
        let (Some(addr), Some(mask)) = (addr.as_sockaddr_in(), mask.as_sockaddr_in()) else {
            continue;
        };
        let ip = addr.ip();
        if ip.is_loopback() {
            continue;
        }
        let prefix = u32::from(mask.ip()).count_ones() as u8;
        let n = network(ip, prefix);
        if !out.contains(&n) {
            out.push(n);
        }
    }
    out
}

fn args(s: &[&str]) -> Vec<String> {
    s.iter().map(|s| s.to_string()).collect()
}

/// The `-A DICER-PROXY ...` rules (without the `iptables -t nat` prefix),
/// in order.
pub fn chain_rules(cfg: &ProxyConfig, local: &[String]) -> Vec<Vec<String>> {
    let mark = format!("{SOCKET_MARK:#x}");
    let mut r = vec![
        args(&["-A", CHAIN, "-m", "mark", "--mark", &mark, "-j", "RETURN"]),
        args(&["-A", CHAIN, "-d", "127.0.0.0/8", "-j", "RETURN"]),
    ];
    if let IpAddr::V4(ip) = cfg.proxy_ip {
        r.push(args(&["-A", CHAIN, "-d", &ip.to_string(), "-j", "RETURN"]));
    }
    r.push(args(&[
        "-A",
        CHAIN,
        "-m",
        "addrtype",
        "--dst-type",
        "LOCAL",
        "-j",
        "RETURN",
    ]));
    for n in local {
        r.push(args(&["-A", CHAIN, "-d", n, "-j", "RETURN"]));
    }
    if cfg.dns {
        let port = cfg.dns_listen.port().to_string();
        for proto in ["udp", "tcp"] {
            r.push(args(&[
                "-A",
                CHAIN,
                "-p",
                proto,
                "--dport",
                "53",
                "-j",
                "REDIRECT",
                "--to-ports",
                &port,
            ]));
        }
    }
    r.push(args(&[
        "-A",
        CHAIN,
        "-p",
        "tcp",
        "-j",
        "REDIRECT",
        "--to-ports",
        &cfg.redirect_port.to_string(),
    ]));
    r
}

fn iptables(a: &[String]) -> anyhow::Result<std::process::Output> {
    let mut full = args(&["-w", "-t", "nat"]);
    full.extend_from_slice(a);
    Command::new("iptables")
        .args(&full)
        .output()
        .context("run iptables (install the iptables package)")
}

fn iptables_ok(a: &[&str]) -> anyhow::Result<bool> {
    Ok(iptables(&args(a))?.status.success())
}

fn iptables_must(a: &[String]) -> anyhow::Result<()> {
    let out = iptables(a)?;
    if !out.status.success() {
        bail!(
            "iptables -t nat {}: {}",
            a.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Creates (or refreshes) the chain and the jump to it. Idempotent.
pub fn apply(cfg: &ProxyConfig) -> anyhow::Result<()> {
    if !iptables_ok(&["-n", "-L", CHAIN])? {
        iptables_must(&args(&["-N", CHAIN]))?;
    }
    iptables_must(&args(&["-F", CHAIN]))?;
    for r in chain_rules(cfg, &local_networks()) {
        iptables_must(&r)?;
    }
    if !iptables_ok(&["-C", "OUTPUT", "-j", CHAIN])? {
        iptables_must(&args(&["-I", "OUTPUT", "1", "-j", CHAIN]))?;
    }
    Ok(())
}

/// Removes the jump and the chain. Idempotent; a missing `iptables` is
/// fine (there is nothing to remove then).
pub fn remove() -> anyhow::Result<()> {
    if Command::new("iptables").arg("--version").output().is_err() {
        return Ok(());
    }
    while iptables_ok(&["-D", "OUTPUT", "-j", CHAIN])? {}
    if iptables_ok(&["-n", "-L", CHAIN])? {
        iptables_must(&args(&["-F", CHAIN]))?;
        iptables_must(&args(&["-X", CHAIN]))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn networks() {
        assert_eq!(
            network(Ipv4Addr::new(169, 254, 220, 6), 30),
            "169.254.220.4/30"
        );
        assert_eq!(network(Ipv4Addr::new(10, 1, 2, 3), 0), "0.0.0.0/0");
        assert_eq!(network(Ipv4Addr::new(10, 1, 2, 3), 32), "10.1.2.3/32");
    }

    #[test]
    fn rules_in_order() {
        let cfg = ProxyConfig {
            proxy_ip: "192.168.223.1".parse().unwrap(),
            ..Default::default()
        };
        let r: Vec<String> = chain_rules(&cfg, &["169.254.220.4/30".into()])
            .iter()
            .map(|r| r.join(" "))
            .collect();
        assert_eq!(
            r,
            [
                "-A DICER-PROXY -m mark --mark 0xd1ce -j RETURN",
                "-A DICER-PROXY -d 127.0.0.0/8 -j RETURN",
                "-A DICER-PROXY -d 192.168.223.1 -j RETURN",
                "-A DICER-PROXY -m addrtype --dst-type LOCAL -j RETURN",
                "-A DICER-PROXY -d 169.254.220.4/30 -j RETURN",
                "-A DICER-PROXY -p udp --dport 53 -j REDIRECT --to-ports 53",
                "-A DICER-PROXY -p tcp --dport 53 -j REDIRECT --to-ports 53",
                "-A DICER-PROXY -p tcp -j REDIRECT --to-ports 15129",
            ]
        );
        let cfg = ProxyConfig {
            dns: false,
            redirect_port: 9,
            ..cfg
        };
        let r = chain_rules(&cfg, &[]);
        assert_eq!(r.len(), 5);
        assert_eq!(
            r[4].join(" "),
            "-A DICER-PROXY -p tcp -j REDIRECT --to-ports 9"
        );
    }
}
