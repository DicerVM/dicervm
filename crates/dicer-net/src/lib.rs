//! Host networking for DicerVM microVMs.
//!
//! This crate reproduces SlicerVM's networking model:
//!
//! * **Bridge mode** (the default): one Linux bridge per host group carries the
//!   gateway address. Every VM gets a TAP device attached to that bridge and an
//!   address from the gateway subnet (or from `range` / `addresses`). Traffic
//!   leaves the host through NAT (masquerade).
//! * **Isolated mode**: every VM's TAP lives in its own network namespace,
//!   which a veth pair joins to the host. The group owns a /22 within
//!   169.254.0.0/16 and every VM gets its own /30 inside it. The host routes and
//!   filters the traffic, so VMs cannot reach each other.
//! * **Macvtap mode**: VMs sit directly on the LAN of a host interface (the
//!   parent) with addresses from a static pool in the LAN's subnet. Firecracker
//!   can only open TUN/TAP devices, not a macvtap's `/dev/tapN`, so each VM
//!   gets a TAP plus a macvlan device on the parent carrying the guest's MAC
//!   address, and two tc `mirred` redirects pass every frame between them.
//!   The result behaves like macvtap: the guest is a separate station on the
//!   LAN, VMs on the same parent reach each other, and the host itself cannot
//!   reach them (macvlan never hands frames between a child and its parent).
//!   No NAT or forward filtering applies.
//!
//! The pure parts (address management, names, MAC addresses, kernel boot
//! arguments and nftables rule generation) live in [`ipam`], [`naming`] and
//! [`firewall`]. [`HostNetwork`] applies the configuration with netlink, a
//! few TUN ioctls and `nft`, and needs `CAP_NET_ADMIN` (in practice: root).
//!
//! State (which addresses are in use) is persisted by the daemon, not here:
//! build an [`Ipam`] from the [`NetworkSpec`] and the addresses already handed
//! out every time it is needed.

pub mod config;
pub mod firewall;
mod host;
pub mod ipam;
pub mod naming;
mod netns;
mod tap;

use std::net::Ipv4Addr;

pub use ipnet::Ipv4Net;

pub use config::{NetRule, NetworkConfig};
pub use host::{HostNetwork, StaleCleanup, VmIface, macvlan_name, netns_enter, netns_name};
pub use ipam::{Ipam, IpamError, Lease, isolated_subnet};
pub use naming::{
    IFNAMSIZ_MAX, is_tap_name, kernel_ip_arg, kernel_ip_arg_with_dns, mac_for, mac_to_string,
    tap_name,
};
pub use tap::attach_like_firecracker;

/// Default DNS servers handed to guests when a host group sets none.
pub const DEFAULT_DNS_SERVERS: [Ipv4Addr; 2] =
    [Ipv4Addr::new(8, 8, 8, 8), Ipv4Addr::new(1, 1, 1, 1)];

/// How a host group connects its VMs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum Mode {
    /// One bridge per group, TAPs attached to it, NAT to the outside.
    #[default]
    Bridge,
    /// One network namespace per VM, joined to the host by a veth pair, with
    /// a /30 per VM out of a /22 in 169.254.0.0/16.
    Isolated,
    /// VMs directly on the parent interface's LAN, with static addresses.
    Macvtap,
}

/// The resolved network settings of one host group.
///
/// Use [`NetworkSpec::from_config`] to build one from the YAML config, or fill
/// it in directly. Per-VM `allow`/`drop` overrides are applied by cloning the
/// group's spec and replacing those lists before calling
/// [`HostNetwork::create_vm_iface`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NetworkSpec {
    /// Host group name. Keys the nftables chains and, in isolated mode, the
    /// hash that picks the group's /22.
    pub group: String,
    pub mode: Mode,
    /// Macvtap mode: parent interface; empty means the default route's.
    pub parent: String,
    /// Bridge device name (bridge mode only).
    pub bridge: String,
    /// TAP device prefix, see [`tap_name`].
    pub tap_prefix: String,
    /// Gateway address with the subnet prefix, e.g. `192.168.137.1/24`.
    /// Required in bridge and macvtap mode, ignored in isolated mode.
    pub gateway: Option<Ipv4Net>,
    /// Inclusive address range to allocate from. In isolated mode the /30
    /// blocks that fit entirely inside the range are used instead of the
    /// hashed /22.
    pub range: Option<(Ipv4Addr, Ipv4Addr)>,
    /// Static list of addresses to allocate from (bridge mode). Takes
    /// precedence over `range`.
    pub addresses: Vec<Ipv4Addr>,
    /// Destinations (optionally with a port) VMs may reach. When non-empty,
    /// everything else is dropped.
    pub allow: Vec<NetRule>,
    /// Destinations (optionally with a port) VMs may not reach. Everything
    /// else is allowed unless `allow` is also set. Where an `allow` and a
    /// `drop` entry overlap, the more specific one wins, see
    /// [`firewall::vm_policy_rules`].
    pub drop: Vec<NetRule>,
    pub dns_servers: Vec<Ipv4Addr>,
}

impl NetworkSpec {
    /// The subnet the group's VMs live in: the gateway's network in bridge
    /// mode, the hashed (or configured) block in isolated mode.
    pub fn subnet(&self) -> Result<Ipv4Net, IpamError> {
        match self.mode {
            Mode::Bridge | Mode::Macvtap => self
                .gateway
                .map(|g| g.trunc())
                .ok_or_else(|| IpamError::InvalidSpec("a gateway is required".into())),
            Mode::Isolated => Ok(match self.range {
                Some((start, end)) => ipam::covering_net(start, end),
                None => isolated_subnet(&self.group),
            }),
        }
    }

    /// DNS servers for the guest, falling back to [`DEFAULT_DNS_SERVERS`].
    pub fn effective_dns(&self) -> Vec<Ipv4Addr> {
        if self.dns_servers.is_empty() {
            DEFAULT_DNS_SERVERS.to_vec()
        } else {
            self.dns_servers.clone()
        }
    }
}
