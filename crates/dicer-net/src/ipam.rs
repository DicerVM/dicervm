//! Deterministic IPv4 address management.
//!
//! [`Ipam`] holds no persistent state of its own: build it from the group's
//! [`NetworkSpec`] and the addresses already handed out, allocate, and let the
//! caller persist the result. Allocation always returns the lowest free
//! address, so the same inputs give the same lease.

use std::collections::BTreeSet;
use std::net::Ipv4Addr;

use ipnet::Ipv4Net;
use sha2::{Digest, Sha256};

use crate::{Mode, NetworkSpec};

/// Base of the link-local block isolated groups carve their /22 from.
pub const LINK_LOCAL: Ipv4Net = match Ipv4Net::new(Ipv4Addr::new(169, 254, 0, 0), 16) {
    Ok(n) => n,
    Err(_) => unreachable!(),
};

/// Prefix length of an isolated group's subnet.
pub const ISOLATED_GROUP_PREFIX: u8 = 22;
/// Prefix length of one isolated VM's link.
pub const ISOLATED_VM_PREFIX: u8 = 30;

/// /22 blocks of 169.254.0.0/16 never picked by [`isolated_subnet`]:
/// 0 and 63 hold the first and last /24, which RFC 3927 reserves, and 42 is
/// 169.254.168.0/22, which holds the cloud metadata address 169.254.169.254.
const RESERVED_ISOLATED_BLOCKS: [u32; 3] = [0, 42, 63];

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IpamError {
    #[error("no free addresses left")]
    Exhausted,
    #[error("address {0} is already in use")]
    InUse(Ipv4Addr),
    #[error("address {0} is outside the network's address pool")]
    OutOfRange(Ipv4Addr),
    #[error("address {0} is reserved (network, gateway or broadcast)")]
    Reserved(Ipv4Addr),
    #[error("invalid network spec: {0}")]
    InvalidSpec(String),
}

pub type Result<T> = std::result::Result<T, IpamError>;

/// An address handed to one VM.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Lease {
    /// VM address with the prefix length of its subnet (/30 in isolated mode).
    pub ip: Ipv4Net,
    pub gateway: Ipv4Addr,
}

impl Lease {
    pub fn netmask(&self) -> Ipv4Addr {
        self.ip.netmask()
    }
}

/// The /22 an isolated group uses when no `range` is configured: a stable
/// hash of the group name picks one of the 61 usable /22 blocks of
/// 169.254.0.0/16.
pub fn isolated_subnet(group: &str) -> Ipv4Net {
    let digest = Sha256::digest(group.as_bytes());
    let mut first = [0u8; 8];
    first.copy_from_slice(&digest[..8]);
    let hash = u64::from_be_bytes(first);

    let blocks = 1u32 << (ISOLATED_GROUP_PREFIX - LINK_LOCAL.prefix_len());
    let usable: Vec<u32> = (0..blocks)
        .filter(|b| !RESERVED_ISOLATED_BLOCKS.contains(b))
        .collect();
    let block = usable[(hash % usable.len() as u64) as usize];
    let base = u32::from(LINK_LOCAL.network()) + (block << (32 - ISOLATED_GROUP_PREFIX));
    Ipv4Net::new(Ipv4Addr::from(base), ISOLATED_GROUP_PREFIX).expect("valid prefix")
}

/// The smallest network containing both addresses.
pub fn covering_net(a: Ipv4Addr, b: Ipv4Addr) -> Ipv4Net {
    let prefix = (u32::from(a) ^ u32::from(b)).leading_zeros() as u8;
    Ipv4Net::new(a, prefix).expect("prefix <= 32").trunc()
}

#[derive(Debug, Clone)]
enum Pool {
    /// Bridge mode: candidate VM addresses, in allocation order.
    Range {
        start: u32,
        end: u32,
    },
    List(Vec<u32>),
    /// Isolated mode: `count` /30 blocks starting at `first`.
    Slots {
        first: u32,
        count: u32,
    },
}

#[derive(Debug, Clone)]
pub struct Ipam {
    subnet: Ipv4Net,
    /// Bridge-mode gateway; isolated gateways are per slot.
    gateway: Option<Ipv4Addr>,
    pool: Pool,
    /// In use: VM addresses (in isolated mode, normalised to the slot's VM
    /// address).
    used: BTreeSet<u32>,
}

impl Ipam {
    /// Builds the allocator for `spec`, marking `used` as taken. Addresses
    /// in `used` that fall outside the pool are ignored.
    pub fn new(spec: &NetworkSpec, used: impl IntoIterator<Item = Ipv4Addr>) -> Result<Self> {
        let mut ipam = match spec.mode {
            Mode::Bridge | Mode::Macvtap => Self::new_bridge(spec)?,
            Mode::Isolated => Self::new_isolated(spec)?,
        };
        for ip in used {
            if let Some(key) = ipam.key_of(ip) {
                ipam.used.insert(key);
            }
        }
        Ok(ipam)
    }

    fn new_bridge(spec: &NetworkSpec) -> Result<Self> {
        let gw = spec
            .gateway
            .ok_or_else(|| IpamError::InvalidSpec("bridge mode requires a gateway".into()))?;
        let subnet = gw.trunc();
        if subnet.prefix_len() > 30 {
            return Err(IpamError::InvalidSpec(format!(
                "gateway subnet {subnet} is too small for VMs"
            )));
        }
        let gateway = gw.addr();
        if gateway == subnet.network() || gateway == subnet.broadcast() {
            return Err(IpamError::InvalidSpec(format!(
                "gateway {gateway} is the network or broadcast address of {subnet}"
            )));
        }
        let mut ipam = Ipam {
            subnet,
            gateway: Some(gateway),
            pool: Pool::Range { start: 0, end: 0 },
            used: BTreeSet::new(),
        };
        ipam.pool = if !spec.addresses.is_empty() {
            let mut list = Vec::with_capacity(spec.addresses.len());
            for &ip in &spec.addresses {
                ipam.check_host(ip)
                    .map_err(|e| IpamError::InvalidSpec(format!("static address {ip}: {e}")))?;
                if !list.contains(&u32::from(ip)) {
                    list.push(u32::from(ip));
                }
            }
            Pool::List(list)
        } else if let Some((start, end)) = spec.range {
            if u32::from(start) > u32::from(end) {
                return Err(IpamError::InvalidSpec(format!(
                    "range start {start} is after its end {end}"
                )));
            }
            for ip in [start, end] {
                if !subnet.contains(&ip) {
                    return Err(IpamError::InvalidSpec(format!(
                        "range address {ip} is outside {subnet}"
                    )));
                }
            }
            // Clamp to host addresses; the gateway is skipped at allocation.
            Pool::Range {
                start: u32::from(start).max(u32::from(subnet.network()) + 1),
                end: u32::from(end).min(u32::from(subnet.broadcast()) - 1),
            }
        } else {
            Pool::Range {
                start: u32::from(subnet.network()) + 1,
                end: u32::from(subnet.broadcast()) - 1,
            }
        };
        Ok(ipam)
    }

    fn new_isolated(spec: &NetworkSpec) -> Result<Self> {
        let (start, end) = match spec.range {
            Some((s, e)) => (u32::from(s), u32::from(e)),
            None => {
                let net = isolated_subnet(&spec.group);
                (u32::from(net.network()), u32::from(net.broadcast()))
            }
        };
        if start > end {
            return Err(IpamError::InvalidSpec(
                "range start is after its end".into(),
            ));
        }
        // First /30 boundary at or after `start`; keep blocks that end by `end`.
        let first = start.checked_add(3).map(|s| s & !3).unwrap_or(u32::MAX);
        let count = if first == u32::MAX || first > end || end - first < 3 {
            0
        } else {
            (end - first + 1) / 4
        };
        if count == 0 {
            return Err(IpamError::InvalidSpec(format!(
                "range {}-{} holds no /30 block",
                Ipv4Addr::from(start),
                Ipv4Addr::from(end)
            )));
        }
        Ok(Ipam {
            subnet: covering_net(Ipv4Addr::from(start), Ipv4Addr::from(end)),
            gateway: None,
            pool: Pool::Slots { first, count },
            used: BTreeSet::new(),
        })
    }

    /// The subnet the pool lives in.
    pub fn subnet(&self) -> Ipv4Net {
        self.subnet
    }

    /// Number of addresses (or /30 slots) the pool holds in total.
    pub fn capacity(&self) -> usize {
        match &self.pool {
            Pool::Range { start, end } => {
                let n = if end >= start {
                    (end - start + 1) as usize
                } else {
                    0
                };
                let gw_in = self
                    .gateway
                    .is_some_and(|g| (*start..=*end).contains(&u32::from(g)));
                n - usize::from(gw_in)
            }
            Pool::List(l) => l.len(),
            Pool::Slots { count, .. } => *count as usize,
        }
    }

    pub fn is_used(&self, ip: Ipv4Addr) -> bool {
        self.key_of(ip).is_some_and(|k| self.used.contains(&k))
    }

    /// Allocates the lowest free address, or `requested` if it is free.
    ///
    /// In bridge mode a requested address may be any host address of the
    /// gateway subnet other than the gateway, even outside `range`. In
    /// isolated mode it must be the VM address (`.2` of a /30) of a slot.
    pub fn allocate(&mut self, requested: Option<Ipv4Addr>) -> Result<Lease> {
        let key = match requested {
            Some(ip) => {
                let key = self.requested_key(ip)?;
                if self.used.contains(&key) {
                    return Err(IpamError::InUse(ip));
                }
                key
            }
            None => self.first_free().ok_or(IpamError::Exhausted)?,
        };
        self.used.insert(key);
        Ok(self.lease_for(key))
    }

    /// Returns `ip` to the pool. Releasing a free or foreign address is a
    /// no-op.
    pub fn release(&mut self, ip: Ipv4Addr) {
        if let Some(key) = self.key_of(ip) {
            self.used.remove(&key);
        }
    }

    fn lease_for(&self, key: u32) -> Lease {
        match self.pool {
            Pool::Slots { .. } => Lease {
                ip: Ipv4Net::new(Ipv4Addr::from(key), ISOLATED_VM_PREFIX).expect("valid"),
                gateway: Ipv4Addr::from(key - 1),
            },
            _ => Lease {
                ip: Ipv4Net::new(Ipv4Addr::from(key), self.subnet.prefix_len()).expect("valid"),
                gateway: self.gateway.expect("bridge mode has a gateway"),
            },
        }
    }

    fn first_free(&self) -> Option<u32> {
        let gw = self.gateway.map(u32::from);
        match &self.pool {
            Pool::Range { start, end } => {
                (*start..=*end).find(|ip| Some(*ip) != gw && !self.used.contains(ip))
            }
            Pool::List(list) => list.iter().copied().find(|ip| !self.used.contains(ip)),
            Pool::Slots { first, count } => (0..*count)
                .map(|i| first + i * 4 + 2)
                .find(|ip| !self.used.contains(ip)),
        }
    }

    /// Checks that `ip` is a usable VM host address of the bridge subnet.
    fn check_host(&self, ip: Ipv4Addr) -> Result<()> {
        if !self.subnet.contains(&ip) {
            return Err(IpamError::OutOfRange(ip));
        }
        if ip == self.subnet.network() || ip == self.subnet.broadcast() || Some(ip) == self.gateway
        {
            return Err(IpamError::Reserved(ip));
        }
        Ok(())
    }

    fn slot_base(&self, ip: Ipv4Addr) -> Option<u32> {
        let Pool::Slots { first, count } = self.pool else {
            return None;
        };
        let ip = u32::from(ip);
        let end = u64::from(first) + u64::from(count) * 4;
        (ip >= first && u64::from(ip) < end).then_some(ip & !3)
    }

    fn requested_key(&self, ip: Ipv4Addr) -> Result<u32> {
        match self.pool {
            Pool::Slots { .. } => {
                let base = self.slot_base(ip).ok_or(IpamError::OutOfRange(ip))?;
                if u32::from(ip) != base + 2 {
                    return Err(IpamError::Reserved(ip));
                }
                Ok(base + 2)
            }
            _ => {
                self.check_host(ip)?;
                Ok(u32::from(ip))
            }
        }
    }

    /// The `used` key for `ip`, or `None` if it cannot be allocated here.
    fn key_of(&self, ip: Ipv4Addr) -> Option<u32> {
        match self.pool {
            Pool::Slots { .. } => self.slot_base(ip).map(|b| b + 2),
            _ => self.check_host(ip).ok().map(|()| u32::from(ip)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ip(s: &str) -> Ipv4Addr {
        s.parse().unwrap()
    }

    fn bridge(gw: &str) -> NetworkSpec {
        NetworkSpec {
            group: "vm".into(),
            mode: Mode::Bridge,
            parent: String::new(),
            bridge: "brvm0".into(),
            tap_prefix: "vm".into(),
            gateway: Some(gw.parse().unwrap()),
            range: None,
            addresses: vec![],
            allow: vec![],
            drop: vec![],
            dns_servers: vec![],
        }
    }

    fn isolated(group: &str) -> NetworkSpec {
        NetworkSpec {
            group: group.into(),
            mode: Mode::Isolated,
            gateway: None,
            ..bridge("192.168.137.1/24")
        }
    }

    #[test]
    fn bridge_allocates_from_dot_two() {
        let mut ipam = Ipam::new(&bridge("192.168.137.1/24"), []).unwrap();
        let a = ipam.allocate(None).unwrap();
        assert_eq!(a.ip, "192.168.137.2/24".parse().unwrap());
        assert_eq!(a.gateway, ip("192.168.137.1"));
        assert_eq!(a.netmask(), ip("255.255.255.0"));
        let b = ipam.allocate(None).unwrap();
        assert_eq!(b.ip.addr(), ip("192.168.137.3"));
        assert_eq!(ipam.capacity(), 253);
    }

    #[test]
    fn bridge_skips_gateway_anywhere_in_subnet() {
        let mut ipam = Ipam::new(&bridge("10.0.0.2/29"), []).unwrap();
        let got: Vec<_> = std::iter::from_fn(|| ipam.allocate(None).ok())
            .map(|l| l.ip.addr())
            .collect();
        assert_eq!(
            got,
            ["10.0.0.1", "10.0.0.3", "10.0.0.4", "10.0.0.5", "10.0.0.6"].map(ip)
        );
        assert_eq!(ipam.allocate(None), Err(IpamError::Exhausted));
    }

    #[test]
    fn bridge_used_addresses_are_skipped() {
        let spec = bridge("192.168.137.1/24");
        let mut ipam = Ipam::new(
            &spec,
            [ip("192.168.137.2"), ip("192.168.137.3"), ip("8.8.8.8")],
        )
        .unwrap();
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.4"));
        assert!(ipam.is_used(ip("192.168.137.2")));
        assert!(!ipam.is_used(ip("8.8.8.8")));
    }

    #[test]
    fn bridge_range() {
        let mut spec = bridge("192.168.137.1/24");
        spec.range = Some((ip("192.168.137.10"), ip("192.168.137.12")));
        let mut ipam = Ipam::new(&spec, [ip("192.168.137.11")]).unwrap();
        assert_eq!(ipam.capacity(), 3);
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.10"));
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.12"));
        assert_eq!(ipam.allocate(None), Err(IpamError::Exhausted));
        // Requests outside the range but inside the subnet are honoured.
        assert_eq!(
            ipam.allocate(Some(ip("192.168.137.200")))
                .unwrap()
                .ip
                .addr(),
            ip("192.168.137.200")
        );
    }

    #[test]
    fn bridge_range_containing_gateway_and_edges() {
        let mut spec = bridge("192.168.137.1/24");
        spec.range = Some((ip("192.168.137.0"), ip("192.168.137.3")));
        let mut ipam = Ipam::new(&spec, []).unwrap();
        assert_eq!(ipam.capacity(), 2);
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.2"));
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.3"));
        assert_eq!(ipam.allocate(None), Err(IpamError::Exhausted));
    }

    #[test]
    fn bridge_invalid_specs() {
        let mut spec = bridge("192.168.137.1/24");
        spec.range = Some((ip("192.168.137.50"), ip("192.168.137.10")));
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
        spec.range = Some((ip("192.168.137.10"), ip("192.168.138.10")));
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
        spec.range = None;
        spec.gateway = None;
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
        assert!(matches!(
            Ipam::new(&bridge("192.168.137.0/24"), []),
            Err(IpamError::InvalidSpec(_))
        ));
        assert!(matches!(
            Ipam::new(&bridge("192.168.137.1/31"), []),
            Err(IpamError::InvalidSpec(_))
        ));
        let mut spec = bridge("192.168.137.1/24");
        spec.addresses = vec![ip("192.168.137.1")];
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
        spec.addresses = vec![ip("10.0.0.1")];
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
    }

    #[test]
    fn bridge_static_addresses_in_listed_order() {
        let mut spec = bridge("192.168.137.1/24");
        spec.range = Some((ip("192.168.137.10"), ip("192.168.137.50")));
        spec.addresses = vec![
            ip("192.168.137.99"),
            ip("192.168.137.20"),
            ip("192.168.137.99"),
        ];
        let mut ipam = Ipam::new(&spec, []).unwrap();
        assert_eq!(ipam.capacity(), 2);
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.99"));
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.20"));
        assert_eq!(ipam.allocate(None), Err(IpamError::Exhausted));
    }

    #[test]
    fn bridge_requested() {
        let mut ipam = Ipam::new(&bridge("192.168.137.1/24"), []).unwrap();
        let l = ipam.allocate(Some(ip("192.168.137.77"))).unwrap();
        assert_eq!(l.ip, "192.168.137.77/24".parse().unwrap());
        assert_eq!(
            ipam.allocate(Some(ip("192.168.137.77"))),
            Err(IpamError::InUse(ip("192.168.137.77")))
        );
        for reserved in ["192.168.137.0", "192.168.137.1", "192.168.137.255"] {
            assert_eq!(
                ipam.allocate(Some(ip(reserved))),
                Err(IpamError::Reserved(ip(reserved)))
            );
        }
        assert_eq!(
            ipam.allocate(Some(ip("10.1.1.1"))),
            Err(IpamError::OutOfRange(ip("10.1.1.1")))
        );
        // Requested addresses do not disturb lowest-first allocation.
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.2"));
    }

    #[test]
    fn release_and_reuse() {
        let mut ipam = Ipam::new(&bridge("192.168.137.1/24"), []).unwrap();
        let a = ipam.allocate(None).unwrap();
        let b = ipam.allocate(None).unwrap();
        ipam.release(a.ip.addr());
        ipam.release(a.ip.addr()); // idempotent
        ipam.release(ip("1.2.3.4")); // foreign: no-op
        assert!(!ipam.is_used(a.ip.addr()));
        assert!(ipam.is_used(b.ip.addr()));
        assert_eq!(ipam.allocate(None).unwrap(), a);
        assert_eq!(ipam.allocate(None).unwrap().ip.addr(), ip("192.168.137.4"));
    }

    #[test]
    fn exhaustion_then_release() {
        let mut ipam = Ipam::new(&bridge("10.0.0.1/30"), []).unwrap();
        let a = ipam.allocate(None).unwrap();
        assert_eq!(a.ip.addr(), ip("10.0.0.2"));
        assert_eq!(ipam.allocate(None), Err(IpamError::Exhausted));
        ipam.release(a.ip.addr());
        assert_eq!(ipam.allocate(None).unwrap(), a);
    }

    #[test]
    fn deterministic() {
        let spec = bridge("192.168.137.1/24");
        let used = [ip("192.168.137.2"), ip("192.168.137.5")];
        let a = Ipam::new(&spec, used).unwrap().allocate(None).unwrap();
        let b = Ipam::new(&spec, used).unwrap().allocate(None).unwrap();
        assert_eq!(a, b);
        assert_eq!(a.ip.addr(), ip("192.168.137.3"));
    }

    #[test]
    fn isolated_subnet_is_stable_aligned_and_avoids_reserved() {
        assert_eq!(isolated_subnet("sbox"), isolated_subnet("sbox"));
        let mut seen = BTreeSet::new();
        for i in 0..2000 {
            let net = isolated_subnet(&format!("group-{i}"));
            assert_eq!(net.prefix_len(), 22);
            assert_eq!(net, net.trunc());
            assert!(LINK_LOCAL.contains(&net));
            for bad in ["169.254.169.254", "169.254.0.1", "169.254.255.254"] {
                assert!(!net.contains(&ip(bad)), "{net} contains {bad}");
            }
            seen.insert(net);
        }
        // The hash spreads over (almost) all 61 usable blocks.
        assert!(seen.len() > 55, "only {} distinct blocks", seen.len());
        assert!(seen.len() <= 61);
    }

    #[test]
    fn isolated_allocates_slash30s() {
        let spec = isolated("sbox");
        let net = isolated_subnet("sbox");
        let base = u32::from(net.network());
        let mut ipam = Ipam::new(&spec, []).unwrap();
        assert_eq!(ipam.subnet(), net);
        assert_eq!(ipam.capacity(), 256);
        let a = ipam.allocate(None).unwrap();
        assert_eq!(a.ip, Ipv4Net::new(Ipv4Addr::from(base + 2), 30).unwrap());
        assert_eq!(a.gateway, Ipv4Addr::from(base + 1));
        assert_eq!(a.netmask(), ip("255.255.255.252"));
        let b = ipam.allocate(None).unwrap();
        assert_eq!(b.ip.addr(), Ipv4Addr::from(base + 6));
        assert_eq!(b.gateway, Ipv4Addr::from(base + 5));

        for _ in 2..256 {
            ipam.allocate(None).unwrap();
        }
        assert_eq!(ipam.allocate(None), Err(IpamError::Exhausted));
        let last = Ipv4Addr::from(base + 1022);
        assert!(ipam.is_used(last));
        ipam.release(last);
        let again = ipam.allocate(None).unwrap();
        assert_eq!(again.ip.addr(), last);
        assert_eq!(again.gateway, Ipv4Addr::from(base + 1021));
    }

    #[test]
    fn isolated_used_and_requested() {
        let net = isolated_subnet("iso");
        let base = u32::from(net.network());
        // Any address inside a slot marks the whole slot used.
        let mut ipam = Ipam::new(&isolated("iso"), [Ipv4Addr::from(base + 1)]).unwrap();
        assert_eq!(
            ipam.allocate(None).unwrap().ip.addr(),
            Ipv4Addr::from(base + 6)
        );

        let want = Ipv4Addr::from(base + 42);
        assert_eq!(
            ipam.allocate(Some(want)).unwrap().gateway,
            Ipv4Addr::from(base + 41)
        );
        assert_eq!(ipam.allocate(Some(want)), Err(IpamError::InUse(want)));
        for off in [40, 41, 43] {
            let bad = Ipv4Addr::from(base + off);
            assert_eq!(ipam.allocate(Some(bad)), Err(IpamError::Reserved(bad)));
        }
        let outside = Ipv4Addr::from(base + 1024 + 2);
        assert_eq!(
            ipam.allocate(Some(outside)),
            Err(IpamError::OutOfRange(outside))
        );
    }

    #[test]
    fn isolated_range() {
        let mut spec = isolated("iso");
        // 169.254.10.1-.20: aligned blocks .4, .8, .12, .16 (.20 would end at .23).
        spec.range = Some((ip("169.254.10.1"), ip("169.254.10.20")));
        let mut ipam = Ipam::new(&spec, []).unwrap();
        assert_eq!(ipam.capacity(), 4);
        let got: Vec<_> = std::iter::from_fn(|| ipam.allocate(None).ok())
            .map(|l| (l.ip.addr(), l.gateway))
            .collect();
        assert_eq!(
            got,
            [
                (ip("169.254.10.6"), ip("169.254.10.5")),
                (ip("169.254.10.10"), ip("169.254.10.9")),
                (ip("169.254.10.14"), ip("169.254.10.13")),
                (ip("169.254.10.18"), ip("169.254.10.17")),
            ]
        );
        assert!(ipam.subnet().contains(&ip("169.254.10.1")));
        assert!(ipam.subnet().contains(&ip("169.254.10.20")));

        spec.range = Some((ip("169.254.10.1"), ip("169.254.10.6")));
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
        spec.range = Some((ip("255.255.255.253"), ip("255.255.255.255")));
        assert!(matches!(
            Ipam::new(&spec, []),
            Err(IpamError::InvalidSpec(_))
        ));
    }

    #[test]
    fn covering() {
        assert_eq!(
            covering_net(ip("192.168.137.10"), ip("192.168.137.50")),
            "192.168.137.0/26".parse::<Ipv4Net>().unwrap()
        );
        assert_eq!(
            covering_net(ip("10.0.0.1"), ip("10.0.0.1")),
            "10.0.0.1/32".parse::<Ipv4Net>().unwrap()
        );
    }

    #[test]
    fn spec_subnet() {
        assert_eq!(
            bridge("192.168.137.1/24").subnet().unwrap(),
            "192.168.137.0/24".parse::<Ipv4Net>().unwrap()
        );
        assert_eq!(isolated("x").subnet().unwrap(), isolated_subnet("x"));
    }
}
