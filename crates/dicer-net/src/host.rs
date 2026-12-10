//! Applying a [`NetworkSpec`] to the host: links via netlink, TAPs via the
//! TUN ioctls, firewall/NAT via `nft -j`.

use std::fs::File;
use std::net::IpAddr;
use std::os::fd::AsRawFd;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use futures::TryStreamExt;
use nftables::schema::Nftables;
use rtnetlink::packet_route::link::MacVlanMode;
use rtnetlink::packet_route::route::{RouteAttribute, RouteHeader};
use rtnetlink::packet_route::tc::TcHandle;
use rtnetlink::{Handle, LinkBridge, LinkMacVlan, LinkUnspec, LinkVeth, RouteMessageBuilder};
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

/// Name of the macvlan device that carries a macvtap-mode VM's traffic
/// between its TAP and the parent interface.
pub fn macvlan_name(tap: &str) -> String {
    let d = Sha256::digest(tap.as_bytes());
    format!("dmv{:02x}{:02x}{:02x}{:02x}", d[0], d[1], d[2], d[3])
}

/// Stops the kernel from configuring IPv6 on a link that only forwards
/// frames: a link-local address derived from the guest's MAC would clash
/// with the guest's own. Best effort (IPv6 may be off altogether).
async fn disable_ipv6(name: &str) {
    let path = format!("/proc/sys/net/ipv6/conf/{name}/disable_ipv6");
    if let Err(e) = tokio::fs::write(&path, "1\n").await
        && e.kind() != std::io::ErrorKind::NotFound
    {
        tracing::debug!("{path}: {e}");
    }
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

/// Sends every frame arriving on link `from` out of link `to`: an ingress
/// qdisc on `from` with a match-all u32 filter and a mirred egress
/// redirect. Replaces an existing ingress qdisc (and with it any filters).
async fn redirect_all(h: &Handle, from: u32, to: u32) -> Result<()> {
    let idx = from as i32;
    // A fresh ingress qdisc drops any filters left from before.
    let mut del = h.qdisc().del(idx);
    del.message_mut().header.parent = TcHandle::INGRESS;
    del.message_mut().header.handle = TcHandle::from(0xffff_0000);
    let _ = del.execute().await;
    h.qdisc()
        .add(idx)
        .ingress()
        .execute()
        .await
        .with_context(|| format!("adding ingress qdisc to link #{from}"))?;
    h.traffic_filter(idx)
        .add()
        .ingress()
        // ETH_P_ALL, in network byte order as tc expects.
        .protocol(0x0003u16.to_be())
        .redirect(to)
        .context("building tc redirect")?
        .execute()
        .await
        .with_context(|| format!("redirecting link #{from} to #{to} (is act_mirred available?)"))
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
        if spec.mode == Mode::Macvtap {
            // No bridge, NAT or forwarding: frames go straight to the LAN.
            let parent = self.parent_of(spec).await?;
            tracing::info!(group = %spec.group, %parent, %subnet, "macvtap network ready");
            return Ok(());
        }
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
            Mode::Macvtap => {
                self.create_macvtap(spec, tap, mac).await?;
                None
            }
        };
        if spec.mode == Mode::Macvtap {
            if !spec.allow.is_empty() || !spec.drop.is_empty() {
                tracing::warn!(tap, "allow/drop rules are not applied in macvtap mode");
            }
        } else {
            apply_nft(&firewall::vm_ruleset(spec, tap, lease)).await?;
        }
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

    /// The parent interface of a macvtap group: `spec.parent`, or the
    /// interface of the IPv4 default route.
    pub async fn parent_of(&self, spec: &NetworkSpec) -> Result<String> {
        if !spec.parent.is_empty() {
            link_index(&self.handle, &spec.parent)
                .await?
                .with_context(|| format!("parent interface {} does not exist", spec.parent))?;
            return Ok(spec.parent.clone());
        }
        self.default_route_iface()
            .await?
            .context("no IPv4 default route to pick a parent interface from; set network.parent")
    }

    async fn default_route_iface(&self) -> Result<Option<String>> {
        let h = &self.handle;
        let mut routes = h
            .route()
            .get(RouteMessageBuilder::<std::net::Ipv4Addr>::new().build())
            .execute();
        let mut best: Option<(u32, u32)> = None; // (priority, oif)
        while let Some(r) = routes.try_next().await.context("listing routes")? {
            if r.header.destination_prefix_length != 0
                || r.header.table != RouteHeader::RT_TABLE_MAIN
            {
                continue;
            }
            let mut oif = None;
            let mut prio = 0;
            for a in &r.attributes {
                match a {
                    RouteAttribute::Oif(i) => oif = Some(*i),
                    RouteAttribute::Priority(p) => prio = *p,
                    _ => {}
                }
            }
            if let Some(oif) = oif
                && best.is_none_or(|(p, _)| prio < p)
            {
                best = Some((prio, oif));
            }
        }
        let Some((_, oif)) = best else {
            return Ok(None);
        };
        let link = h
            .link()
            .get()
            .match_index(oif)
            .execute()
            .try_next()
            .await
            .context("looking up the default route's interface")?;
        Ok(link.and_then(|l| {
            l.attributes.into_iter().find_map(|a| match a {
                rtnetlink::packet_route::link::LinkAttribute::IfName(n) => Some(n),
                _ => None,
            })
        }))
    }

    /// A TAP for Firecracker plus a macvlan on the parent with the guest's
    /// MAC, joined by tc mirred redirects in both directions.
    async fn create_macvtap(&self, spec: &NetworkSpec, tap: &str, mac: [u8; 6]) -> Result<()> {
        let h = &self.handle;
        let parent = self.parent_of(spec).await?;
        let parent_idx = require_link(h, &parent).await?;
        let name = tap.to_string();
        tokio::task::spawn_blocking(move || tap::create_persistent_tap(&name))
            .await?
            .with_context(|| format!("creating TAP {tap}"))?;
        let tap_idx = require_link(h, tap).await?;

        // Recreate the macvlan so its MAC and parent are current.
        let mv = macvlan_name(tap);
        delete_link(h, &mv).await?;
        h.link()
            .add(
                LinkMacVlan::new(&mv, parent_idx, MacVlanMode::Bridge)
                    .address(mac.to_vec())
                    .build(),
            )
            .execute()
            .await
            .with_context(|| format!("creating macvlan {mv} on {parent}"))?;
        let mv_idx = require_link(h, &mv).await?;
        disable_ipv6(tap).await;
        disable_ipv6(&mv).await;

        for (from, to) in [(tap_idx, mv_idx), (mv_idx, tap_idx)] {
            redirect_all(h, from, to).await?;
        }
        set_up(h, mv_idx, None).await?;
        set_up(h, tap_idx, None).await?;
        Ok(())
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
            None => {
                delete_link(h, &iface.tap).await?;
                // Macvtap mode; nothing to do otherwise.
                delete_link(h, &macvlan_name(&iface.tap)).await?;
            }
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

/// What [`HostNetwork::cleanup_stale_group`] removed.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StaleCleanup {
    /// TAP devices and host-side veth ends.
    pub links: Vec<String>,
    /// Network namespaces of isolated VMs.
    pub namespaces: Vec<String>,
    /// nftables chains in the `dicer` table.
    pub chains: Vec<String>,
    /// The group's bridge, when it existed.
    pub bridge: Option<String>,
}

impl StaleCleanup {
    pub fn is_empty(&self) -> bool {
        self.links.is_empty()
            && self.namespaces.is_empty()
            && self.chains.is_empty()
            && self.bridge.is_none()
    }
}

/// Names of the chains in the `dicer` table; empty when there is no table.
async fn dicer_chains() -> Result<Vec<String>> {
    use nftables::schema::{NfListObject, NfObject};
    let ruleset = match nftables::helper::get_current_ruleset_with_args_async(
        nftables::helper::DEFAULT_NFT,
        &["list", "chains", "ip"],
    )
    .await
    {
        Ok(r) => r,
        Err(e) => return Err(e).context("listing nftables chains (is `nft` installed?)"),
    };
    Ok(ruleset
        .objects
        .iter()
        .filter_map(|o| match o {
            NfObject::ListObject(NfListObject::Chain(c)) if c.table == firewall::TABLE => {
                Some(c.name.to_string())
            }
            _ => None,
        })
        .collect())
}

impl HostNetwork {
    /// Removes what an unclean exit may have left of the group: TAP devices
    /// (bridge mode: TUN devices named like the group's TAPs that are on the
    /// group's bridge or on no bridge; isolated mode: veth host ends and
    /// `dicer-<tap>` namespaces; macvtap mode: TAPs and their macvlans), the
    /// policy and NAT chains, and the bridge.
    ///
    /// Only for daemon start-up: it also removes what a running daemon for
    /// the same group would be using. Firecracker processes holding the
    /// TAPs should be killed first.
    pub async fn cleanup_stale_group(&self, spec: &NetworkSpec) -> Result<StaleCleanup> {
        use rtnetlink::packet_route::link::{InfoKind, LinkAttribute, LinkInfo};
        let h = &self.handle;
        let mut done = StaleCleanup::default();
        let bridge_idx = match spec.mode {
            Mode::Bridge => link_index(h, &spec.bridge).await?,
            Mode::Isolated | Mode::Macvtap => None,
        };
        let mut links = Vec::new();
        let mut stream = h.link().get().execute();
        while let Some(msg) = stream.try_next().await.context("listing links")? {
            let mut name = None;
            let mut kind = None;
            let mut controller = None;
            for a in &msg.attributes {
                match a {
                    LinkAttribute::IfName(n) => name = Some(n.clone()),
                    LinkAttribute::Controller(c) => controller = Some(*c),
                    LinkAttribute::LinkInfo(infos) => {
                        for i in infos {
                            if let LinkInfo::Kind(k) = i {
                                kind = Some(k.clone());
                            }
                        }
                    }
                    _ => {}
                }
            }
            let Some(name) = name else { continue };
            if !crate::is_tap_name(&spec.tap_prefix, &name) {
                continue;
            }
            let ours = match spec.mode {
                Mode::Bridge => {
                    kind == Some(InfoKind::Tun)
                        && (controller.is_none() || controller == bridge_idx)
                }
                Mode::Isolated => kind == Some(InfoKind::Veth),
                // TAPs here are on no bridge; their macvlans go with them below.
                Mode::Macvtap => kind == Some(InfoKind::Tun) && controller.is_none(),
            };
            if ours {
                links.push(name);
            }
        }
        for name in links {
            delete_link(h, &name).await?;
            match spec.mode {
                Mode::Isolated => delete_link(h, &veth_peer_tmp_name(&name)).await?,
                Mode::Macvtap => delete_link(h, &macvlan_name(&name)).await?,
                Mode::Bridge => {}
            }
            done.links.push(name);
        }
        if spec.mode == Mode::Isolated
            && let Ok(dir) = std::fs::read_dir(netns::NETNS_DIR)
        {
            let mut names: Vec<String> = dir
                .filter_map(|e| e.ok())
                .filter_map(|e| e.file_name().into_string().ok())
                .filter(|n| {
                    n.strip_prefix("dicer-")
                        .is_some_and(|tap| crate::is_tap_name(&spec.tap_prefix, tap))
                })
                .collect();
            names.sort();
            for n in names {
                netns::delete(&n).await?;
                done.namespaces.push(n);
            }
        }
        let chains = firewall::group_chains(&spec.group, &spec.tap_prefix, &dicer_chains().await?);
        for c in chains {
            apply_nft(&firewall::chain_teardown(&c)).await?;
            done.chains.push(c);
        }
        if bridge_idx.is_some() {
            delete_link(h, &spec.bridge).await?;
            done.bridge = Some(spec.bridge.clone());
        }
        Ok(done)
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
        assert!(macvlan_name(&t).len() <= crate::IFNAMSIZ_MAX);
        assert_ne!(macvlan_name("vm1"), veth_peer_tmp_name("vm1"));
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
