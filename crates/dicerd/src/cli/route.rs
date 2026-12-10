//! `vm route`: route commands for reaching bridge-mode VM subnets from another machine.

use anyhow::Context;
use clap::Args;
use dicer_net::Mode;
use dicerd::config::Config;
use std::{net::IpAddr, path::PathBuf};

#[derive(Args)]
pub struct RouteArgs {
    /// Daemon config file.
    pub config: PathBuf,
    /// Print commands for this OS only: `linux` or `darwin`.
    #[arg(long, value_parser = ["linux", "darwin"])]
    pub os: Option<String>,
    /// The DicerVM host's address as seen from the other machine
    /// (default: the address of the interface with the default route).
    #[arg(long)]
    pub host_ip: Option<IpAddr>,
}

/// The local address used for outbound traffic.
fn primary_ip() -> anyhow::Result<IpAddr> {
    let s = std::net::UdpSocket::bind("0.0.0.0:0")?;
    s.connect("192.0.2.1:9")
        .context("no default route; pass --host-ip")?;
    Ok(s.local_addr()?.ip())
}

pub fn run(a: &RouteArgs) -> anyhow::Result<i32> {
    let cfg = Config::load(&a.config)?;
    let host_ip = match a.host_ip {
        Some(ip) => ip,
        None => primary_ip()?,
    };
    let mut subnets = vec![];
    for g in &cfg.host_groups {
        let spec = g.network_spec()?;
        match (spec.mode, spec.gateway) {
            (Mode::Bridge, Some(gw)) => subnets.push((g.name.clone(), gw.trunc().to_string())),
            (Mode::Macvtap, _) => eprintln!(
                "# host group {}: macvtap VMs are on the LAN already; no route needed",
                g.name
            ),
            _ => eprintln!(
                "# host group {}: isolated networking is not routable; use `dicer vm forward`",
                g.name
            ),
        }
    }
    let linux = a.os.as_deref() != Some("darwin");
    let darwin = a.os.as_deref() != Some("linux");
    if linux {
        if darwin {
            println!("# Linux");
        }
        for (_, net) in &subnets {
            println!("sudo ip route add {net} via {host_ip}");
        }
    }
    if darwin {
        if linux {
            println!("# macOS");
        }
        for (_, net) in &subnets {
            println!("sudo route -n add -net {net} {host_ip}");
        }
    }
    Ok(0)
}
