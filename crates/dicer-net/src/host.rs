//! Applying a [`NetworkSpec`] to the host: links via netlink, TAPs via the
//! TUN ioctls, firewall/NAT via `nft -j`.

use std::fs::File;
use std::net::IpAddr;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use futures::TryStreamExt;
use nftables::schema::Nftables;
use rtnetlink::{Handle, LinkBridge, LinkUnspec, LinkVeth};
use sha2::{Digest, Sha256};

use crate::ipam::Lease;
use crate::naming::mac_for;
use crate::{Mode, NetworkSpec, firewall, netns, tap};

/// Name of the bridge inside an isolated VM's namespace.
const NS_BRIDGE: &str = "br0";
/// Name of the namespace end of an isolated VM's veth pair.
const NS_VETH: &str = "veth0";

/// The network interface handed to one VM.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VmIface {
    /// TAP device name to give Firecracker (`host_dev_name`). In isolated
    /// mode it exists only inside [`VmIface::netns`]; the host end of the
    /// VM's veth pair carries the same name in the host namespace.
    pub tap: String,
    /// Isolated mode: the network namespace (under `/run/netns`) Firecracker
    /// must run in.
    pub netns: Option<String>,
    /// Guest MAC address (Firecracker `guest_mac`).
    pub mac: [u8; 6],
}

impl VmIface {
    /// `/run/netns/<name>` for isolated VMs, for `setns(2)`/`ip netns exec`;
    /// see [`crate::netns_enter`].
    pub fn netns_path(&self) -> Option<PathBuf> {
        self.netns.as_deref().map(netns::path)
    }

    /// The guest MAC formatted as `aa:bb:cc:dd:ee:ff`.
    pub fn mac_string(&self) -> String {
        crate::mac_to_string(&self.mac)
    }
}

/// Moves the calling thread into a network namespace (by path). Use it in
/// `Command::pre_exec` to start Firecracker inside [`VmIface::netns_path`].
pub fn netns_enter(path: &std::path::Path) -> std::io::Result<()> {
    netns::enter(path)
}

/// Name of the network namespace an isolated VM with TAP `tap` lives in.
pub fn netns_name(tap: &str) -> String {
    format!("dicer-{tap}")
}

/// A host-unique temporary name for the namespace end of a veth pair, used
/// until it is moved into the namespace and renamed.
fn veth_peer_tmp_name(tap: &str) -> String {
    let d = Sha256::digest(tap.as_bytes());
    format!("dvp{:02x}{:02x}{:02x}{:02x}", d[0], d[1], d[2], d[3])
}

fn has_errno(e: &rtnetlink::Error, errno: i32) -> bool {
    matches!(e, rtnetlink::Error::NetlinkError(m) if m.raw_code().abs() == errno)
}

async fn link_index(h: &Handle, name: &str) -> Result<Option<u32>> {
    match h
        .link()
        .get()
        .match_name(name.to_string())
        .execute()
        .try_next()
        .await
    {
        Ok(Some(msg)) => Ok(Some(msg.header.index)),
        Ok(None) => Ok(None),
        Err(e) if has_errno(&e, libc_errno::ENODEV) => Ok(None),
        Err(e) => Err(e).with_context(|| format!("looking up link {name}")),
    }
}

async fn require_link(h: &Handle, name: &str) -> Result<u32> {
    link_index(h, name)
        .await?
        .with_context(|| format!("link {name} does not exist"))
}

async fn delete_link(h: &Handle, name: &str) -> Result<()> {
    if let Some(idx) = link_index(h, name).await? {
        match h.link().del(idx).execute().await {
            Ok(()) => {}
            Err(e) if has_errno(&e, libc_errno::ENODEV) => {}
            Err(e) => return Err(e).with_context(|| format!("deleting link {name}")),
        }
    }
    Ok(())
}

async fn ensure_bridge(h: &Handle, name: &str) -> Result<u32> {
    if let Some(idx) = link_index(h, name).await? {
        return Ok(idx);
    }
    match h.link().add(LinkBridge::new(name).build()).execute().await {
        Ok(()) => {}
        Err(e) if has_errno(&e, libc_errno::EEXIST) => {}
        Err(e) => return Err(e).with_context(|| format!("creating bridge {name}")),
    }
    require_link(h, name).await
}

async fn set_up(h: &Handle, idx: u32, controller: Option<u32>) -> Result<()> {
    let mut b = LinkUnspec::new_with_index(idx).up();
    if let Some(c) = controller {
        b = b.controller(c);
    }
    h.link()
        .set(b.build())
        .execute()
        .await
        .with_context(|| format!("configuring link #{idx}"))
}

async fn ensure_addr(h: &Handle, idx: u32, ip: std::net::Ipv4Addr, prefix: u8) -> Result<()> {
    match h.address().add(idx, IpAddr::V4(ip), prefix).execute().await {
        Ok(()) => Ok(()),
        Err(e) if has_errno(&e, libc_errno::EEXIST) => Ok(()),
        Err(e) => Err(e).with_context(|| format!("adding {ip}/{prefix} to link #{idx}")),
    }
}

async fn apply_nft(n: &Nftables<'_>) -> Result<()> {
    nftables::helper::apply_ruleset_async(n)
        .await
        .context("applying nftables rules (is `nft` installed?)")
}

async fn enable_ip_forward() -> Result<()> {
    const PATH: &str = "/proc/sys/net/ipv4/ip_forward";
    if tokio::fs::read_to_string(PATH)
        .await
        .is_ok_and(|v| v.trim() == "1")
    {
        return Ok(());
    }
    tokio::fs::write(PATH, "1\n")
        .await
        .context("enabling net.ipv4.ip_forward")
}

/// errno values netlink reports (as negatives).
mod libc_errno {
    pub use nix::libc::{EEXIST, ENODEV};
}

/// Applies networking state to the host. Needs `CAP_NET_ADMIN` and
/// `CAP_SYS_ADMIN` (namespaces, mounts), plus `nft` on `PATH`.
#[derive(Clone)]
pub struct HostNetwork {
    handle: Handle,
}

impl HostNetwork {
    /// Opens a netlink connection. Must be called inside a tokio runtime.
    pub async fn new() -> Result<Self> {
        let (conn, handle, _) = rtnetlink::new_connection().context("opening netlink socket")?;
        tokio::spawn(conn);
        Ok(HostNetwork { handle })
    }

    /// Prepares the group: IP forwarding, NAT for its subnet and, in bridge
    /// mode, the bridge with the gateway address. Idempotent.
    pub async fn ensure_group(&self, spec: &NetworkSpec) -> Result<()> {
        let subnet = spec.subnet()?;
        enable_ip_forward().await?;
        if spec.mode == Mode::Bridge {
            let gw = spec.gateway.context("bridge mode requires a gateway")?;
            let h = &self.handle;
            let idx = ensure_bridge(h, &spec.bridge).await?;
            ensure_addr(h, idx, gw.addr(), gw.prefix_len()).await?;
            set_up(h, idx, None).await?;
        }
        apply_nft(&firewall::group_ruleset(&spec.group, subnet)).await?;
        tracing::debug!(group = %spec.group, %subnet, "network group ready");
        Ok(())
    }

    /// Creates the VM's TAP and its forward policy (`spec.allow`/`spec.drop`,
    /// so pass a spec with any per-VM override applied). Idempotent.
    ///
    /// * Bridge mode: a TAP on the host, attached to the group's bridge.
    ///   [`HostNetwork::ensure_group`] must have run.
    /// * Isolated mode: a namespace `dicer-<tap>` holding the TAP and a
    ///   bridge to the namespace end of a veth pair; the host end, named
    ///   `<tap>`, carries the lease's gateway address.
    pub async fn create_vm_iface(
        &self,
        spec: &NetworkSpec,
        tap: &str,
        hostname: &str,
        lease: &Lease,
    ) -> Result<VmIface> {
        let mac = mac_for(&spec.group, hostname);
        let netns = match spec.mode {
            Mode::Bridge => {
                self.create_bridged_tap(spec, tap).await?;
                None
            }
            Mode::Isolated => Some(self.create_isolated(tap, lease).await?),
        };
        apply_nft(&firewall::vm_ruleset(spec, tap, lease)).await?;
        tracing::debug!(tap, hostname, ip = %lease.ip, "vm interface ready");
        Ok(VmIface {
            tap: tap.to_string(),
            netns,
            mac,
        })
    }

    async fn create_bridged_tap(&self, spec: &NetworkSpec, tap: &str) -> Result<()> {
        let h = &self.handle;
        let br = link_index(h, &spec.bridge).await?.with_context(|| {
            format!("bridge {} is missing; call ensure_group first", spec.bridge)
        })?;
        let name = tap.to_string();
        tokio::task::spawn_blocking(move || tap::create_persistent_tap(&name))
            .await?
            .with_context(|| format!("creating TAP {tap}"))?;
        let idx = require_link(h, tap).await?;
        set_up(h, idx, Some(br)).await
    }

    async fn create_isolated(&self, tap: &str, lease: &Lease) -> Result<String> {
        let h = &self.handle;
        let ns_name = netns_name(tap);
        let ns_path = netns::path(&ns_name);
        netns::create(&ns_name).await?;

        // Inside: TAP and veth end bridged together, so the guest is on the
        // same L2 segment as the host end of the veth (its gateway).
        let tap_owned = tap.to_string();
        netns::run_in(ns_path.clone(), move |h| {
            Box::pin(async move {
                tap::create_persistent_tap(&tap_owned)
                    .with_context(|| format!("creating TAP {tap_owned}"))?;
                if let Some(lo) = link_index(&h, "lo").await? {
                    set_up(&h, lo, None).await?;
                }
                let br = ensure_bridge(&h, NS_BRIDGE).await?;
                set_up(&h, br, None).await?;
                let t = require_link(&h, &tap_owned).await?;
                set_up(&h, t, Some(br)).await
            })
        })
        .await?;

        // A fresh veth pair every time: deleting the host end also removes
        // any half-configured namespace end left by an earlier attempt.
        let peer = veth_peer_tmp_name(tap);
        delete_link(h, tap).await?;
        delete_link(h, &peer).await?;
        h.link()
            .add(LinkVeth::new(tap, &peer).build())
            .execute()
            .await
            .with_context(|| format!("creating veth pair {tap}/{peer}"))?;
        let peer_idx = require_link(h, &peer).await?;
        let ns_file =
            File::open(&ns_path).with_context(|| format!("opening {}", ns_path.display()))?;
        h.link()
            .set(
                LinkUnspec::new_with_index(peer_idx)
                    .setns_by_fd(ns_file.as_raw_fd())
                    .build(),
            )
            .execute()
            .await
            .with_context(|| format!("moving {peer} into {ns_name}"))?;
        drop(ns_file);

        netns::run_in(ns_path, move |h| {
            Box::pin(async move {
                delete_link(&h, NS_VETH).await?;
                let idx = require_link(&h, &peer).await?;
                h.link()
                    .set(
                        LinkUnspec::new_with_index(idx)
                            .name(NS_VETH.to_string())
                            .build(),
                    )
                    .execute()
                    .await
                    .context("renaming veth")?;
                let br = require_link(&h, NS_BRIDGE).await?;
                set_up(&h, idx, Some(br)).await
            })
        })
        .await?;

        let host_idx = require_link(h, tap).await?;
        ensure_addr(h, host_idx, lease.gateway, lease.ip.prefix_len()).await?;
        set_up(h, host_idx, None).await?;
        Ok(ns_name)
    }

    /// Removes the VM's TAP (or namespace and veth pair) and its policy
    /// chain. Idempotent.
    pub async fn delete_vm_iface(&self, iface: &VmIface) -> Result<()> {
        let h = &self.handle;
        apply_nft(&firewall::vm_teardown(&iface.tap)).await?;
        match &iface.netns {
            None => delete_link(h, &iface.tap).await?,
            Some(name) => {
                let path = netns::path(name);
                if path.exists() {
                    let tap = iface.tap.clone();
                    // Best effort: the namespace may be half-made.
                    if let Err(e) = netns::run_in(path, move |h| {
                        Box::pin(async move { delete_link(&h, &tap).await })
                    })
                    .await
                    {
                        tracing::warn!(netns = %name, "removing TAP in namespace: {e:#}");
                    }
                }
                delete_link(h, &iface.tap).await?;
                delete_link(h, &veth_peer_tmp_name(&iface.tap)).await?;
                netns::delete(name).await?;
            }
        }
        Ok(())
    }

    /// Sets the VM's TAP down (`up == false`) or up again. A down TAP drops
    /// everything the guest sends or would receive: used to quarantine a
    /// memory fork until it has taken on its own identity.
    pub async fn set_vm_iface_up(&self, iface: &VmIface, up: bool) -> Result<()> {
        async fn set(h: Handle, tap: String, up: bool) -> Result<()> {
            let idx = require_link(&h, &tap).await?;
            let b = LinkUnspec::new_with_index(idx);
            let b = if up { b.up() } else { b.down() };
            h.link()
                .set(b.build())
                .execute()
                .await
                .with_context(|| format!("setting {tap} {}", if up { "up" } else { "down" }))
        }
        let tap = iface.tap.clone();
        match &iface.netns {
            None => set(self.handle.clone(), tap, up).await,
            Some(name) => {
                netns::run_in(netns::path(name), move |h| Box::pin(set(h, tap, up))).await
            }
        }
    }

    /// Removes the group's NAT chain and, in bridge mode, its bridge. VM
    /// interfaces should be deleted first. Leaves `ip_forward` alone.
    pub async fn teardown_group(&self, spec: &NetworkSpec) -> Result<()> {
        apply_nft(&firewall::group_teardown(&spec.group)).await?;
        if spec.mode == Mode::Bridge {
            if spec.bridge.is_empty() {
                bail!("bridge mode spec without a bridge name");
            }
            delete_link(&self.handle, &spec.bridge).await?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_names_fit() {
        let t = crate::tap_name("abcdefghijklmn", 4_000_000);
        assert!(veth_peer_tmp_name(&t).len() <= crate::IFNAMSIZ_MAX);
        assert_eq!(veth_peer_tmp_name("vm1"), veth_peer_tmp_name("vm1"));
        assert_ne!(veth_peer_tmp_name("vm1"), veth_peer_tmp_name("vm2"));
        assert_eq!(netns_name("vm1"), "dicer-vm1");
    }

    #[test]
    fn iface_paths() {
        let i = VmIface {
            tap: "vm1".into(),
            netns: Some("dicer-vm1".into()),
            mac: [2, 0, 0, 0, 0, 1],
        };
        assert_eq!(
            i.netns_path().unwrap(),
            PathBuf::from("/run/netns/dicer-vm1")
        );
        assert_eq!(i.mac_string(), "02:00:00:00:00:01");
        let b = VmIface { netns: None, ..i };
        assert_eq!(b.netns_path(), None);
    }
}
