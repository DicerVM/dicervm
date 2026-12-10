//! Making sure the bind address exists on the host: when no interface owns
//! it, a dummy interface named after the address gets it.

use anyhow::{Context, bail};
use futures::TryStreamExt;
use rtnetlink::packet_route::address::AddressAttribute;
use rtnetlink::{Handle, LinkDummy, LinkUnspec};
use std::net::{IpAddr, Ipv4Addr};

/// A parsed `--bind`: an address and, for the CIDR form, a prefix length.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bind {
    pub ip: IpAddr,
    pub prefix: Option<u8>,
}

impl std::str::FromStr for Bind {
    type Err = String;
    fn from_str(s: &str) -> Result<Self, String> {
        let (ip, prefix) = match s.split_once('/') {
            Some((ip, p)) => (
                ip,
                Some(
                    p.parse::<u8>()
                        .map_err(|_| format!("invalid prefix in {s:?}"))?,
                ),
            ),
            None => (s, None),
        };
        let ip: IpAddr = ip
            .parse()
            .map_err(|_| format!("invalid bind address {s:?}"))?;
        let max = if ip.is_ipv4() { 32 } else { 128 };
        if prefix.is_some_and(|p| p > max) {
            return Err(format!("invalid prefix in {s:?}"));
        }
        Ok(Self { ip, prefix })
    }
}

/// Stable name of the dummy interface for `ip` (`dpx` + 8 hex digits).
pub fn dummy_name(ip: Ipv4Addr) -> String {
    let o = ip.octets();
    format!("dpx{:02x}{:02x}{:02x}{:02x}", o[0], o[1], o[2], o[3])
}

fn has_errno(e: &rtnetlink::Error, errno: i32) -> bool {
    matches!(e, rtnetlink::Error::NetlinkError(m) if m.raw_code().abs() == errno)
}
const EEXIST: i32 = 17;

/// Ensures `bind.ip` is a local address. Unspecified and loopback addresses
/// are left alone. When another interface already has the address nothing
/// is changed; otherwise the per-address dummy interface is created (or
/// updated to the requested prefix, /32 by default) and brought up.
/// Returns the dummy interface's name when the address is on it.
pub async fn ensure_bind(bind: Bind) -> anyhow::Result<Option<String>> {
    if bind.ip.is_unspecified() || bind.ip.is_loopback() {
        return Ok(None);
    }
    let IpAddr::V4(ip) = bind.ip else {
        bail!(
            "only IPv4 addresses can be set up automatically; add {} to an interface first",
            bind.ip
        );
    };
    let prefix = bind.prefix.unwrap_or(32);
    let (conn, h, _) = rtnetlink::new_connection().context("open netlink socket")?;
    tokio::spawn(conn);
    let name = dummy_name(ip);
    let dummy_idx = link_index(&h, &name).await?;

    // Who owns the address now?
    let mut owners = vec![];
    let mut addrs = h.address().get().execute();
    while let Some(msg) = addrs.try_next().await.context("list addresses")? {
        let has = msg.attributes.iter().any(|a| {
            matches!(a, AddressAttribute::Address(x) | AddressAttribute::Local(x) if *x == IpAddr::V4(ip))
        });
        if has {
            owners.push((msg.header.index, msg.header.prefix_len, msg));
        }
    }
    if let Some((_, p, _)) = owners.iter().find(|(i, _, _)| Some(*i) == dummy_idx)
        && (bind.prefix.is_none() || *p == prefix)
    {
        tracing::info!("{ip} is on {name}");
        set_up(&h, dummy_idx.unwrap()).await?;
        return Ok(Some(name));
    }
    if owners.iter().any(|(i, _, _)| Some(*i) != dummy_idx) {
        tracing::info!("{ip} is already on a local interface; not creating {name}");
        return Ok(None);
    }

    let idx = match dummy_idx {
        Some(i) => i,
        None => {
            match h.link().add(LinkDummy::new(&name).build()).execute().await {
                Ok(()) => {}
                Err(e) if has_errno(&e, EEXIST) => {}
                Err(e) => {
                    return Err(e).with_context(|| {
                        format!("create dummy interface {name} (needs CAP_NET_ADMIN; run as root)")
                    });
                }
            }
            link_index(&h, &name)
                .await?
                .with_context(|| format!("{name} missing after creation"))?
        }
    };
    // Replace an address with another prefix on our own interface.
    for (i, _, msg) in owners {
        if i == idx {
            h.address()
                .del(msg)
                .execute()
                .await
                .with_context(|| format!("remove old address from {name}"))?;
        }
    }
    match h.address().add(idx, IpAddr::V4(ip), prefix).execute().await {
        Ok(()) => {}
        Err(e) if has_errno(&e, EEXIST) => {}
        Err(e) => return Err(e).with_context(|| format!("add {ip}/{prefix} to {name}")),
    }
    set_up(&h, idx).await?;
    tracing::info!("added {ip}/{prefix} to dummy interface {name}");
    Ok(Some(name))
}

/// Deletes a dummy interface made by [`ensure_bind`]; a missing one is
/// not an error.
pub async fn remove_dummy(name: &str) -> anyhow::Result<()> {
    if !name.starts_with("dpx") {
        bail!("{name} is not a proxy dummy interface");
    }
    let (conn, h, _) = rtnetlink::new_connection().context("open netlink socket")?;
    tokio::spawn(conn);
    let Some(idx) = link_index(&h, name).await? else {
        return Ok(());
    };
    h.link()
        .del(idx)
        .execute()
        .await
        .with_context(|| format!("delete {name}"))?;
    tracing::info!("removed dummy interface {name}");
    Ok(())
}

/// The networks of the host's own addresses, loopback excluded.
pub async fn local_subnets() -> anyhow::Result<Vec<ipnet::IpNet>> {
    let (conn, h, _) = rtnetlink::new_connection().context("open netlink socket")?;
    tokio::spawn(conn);
    let mut out: Vec<ipnet::IpNet> = vec![];
    let mut addrs = h.address().get().execute();
    while let Some(msg) = addrs.try_next().await.context("list addresses")? {
        let ip = msg.attributes.iter().find_map(|a| match a {
            AddressAttribute::Local(x) => Some(*x),
            _ => None,
        });
        let ip = ip.or_else(|| {
            msg.attributes.iter().find_map(|a| match a {
                AddressAttribute::Address(x) => Some(*x),
                _ => None,
            })
        });
        let Some(ip) = ip.filter(|ip| !ip.is_loopback()) else {
            continue;
        };
        if let Ok(net) = ipnet::IpNet::new(ip, msg.header.prefix_len) {
            let net = net.trunc();
            if !out.contains(&net) {
                out.push(net);
            }
        }
    }
    Ok(out)
}

async fn link_index(h: &Handle, name: &str) -> anyhow::Result<Option<u32>> {
    const ENODEV: i32 = 19;
    match h
        .link()
        .get()
        .match_name(name.to_string())
        .execute()
        .try_next()
        .await
    {
        Ok(Some(m)) => Ok(Some(m.header.index)),
        Ok(None) => Ok(None),
        Err(e) if has_errno(&e, ENODEV) => Ok(None),
        Err(e) => Err(e).with_context(|| format!("look up link {name}")),
    }
}

async fn set_up(h: &Handle, idx: u32) -> anyhow::Result<()> {
    h.link()
        .set(LinkUnspec::new_with_index(idx).up().build())
        .execute()
        .await
        .with_context(|| format!("bring up link #{idx}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_name() {
        let b: Bind = "192.168.222.1".parse().unwrap();
        assert_eq!(b.prefix, None);
        let b: Bind = "192.168.222.1/24".parse().unwrap();
        assert_eq!(b.prefix, Some(24));
        assert!("192.168.222.1/33".parse::<Bind>().is_err());
        assert!("nope".parse::<Bind>().is_err());
        assert_eq!(dummy_name("192.168.222.1".parse().unwrap()), "dpxc0a8de01");
    }
}
