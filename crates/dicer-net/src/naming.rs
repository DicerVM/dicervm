//! Interface names, MAC addresses and guest kernel arguments.

use std::fmt::Write as _;
use std::net::Ipv4Addr;

use sha2::{Digest, Sha256};

use crate::ipam::Lease;

/// Longest interface name Linux accepts (`IFNAMSIZ - 1`).
pub const IFNAMSIZ_MAX: usize = 15;

/// A stable MAC address for a VM: a hash of the group and hostname with the
/// locally administered bit set and the multicast bit cleared.
pub fn mac_for(group: &str, hostname: &str) -> [u8; 6] {
    let mut h = Sha256::new();
    h.update(group.as_bytes());
    h.update([0]);
    h.update(hostname.as_bytes());
    let digest = h.finalize();
    let mut mac = [0u8; 6];
    mac.copy_from_slice(&digest[..6]);
    mac[0] = (mac[0] & 0xfc) | 0x02;
    mac
}

/// Formats a MAC address as `aa:bb:cc:dd:ee:ff`, as Firecracker expects.
pub fn mac_to_string(mac: &[u8; 6]) -> String {
    let mut s = String::with_capacity(17);
    for (i, b) in mac.iter().enumerate() {
        if i > 0 {
            s.push(':');
        }
        let _ = write!(s, "{b:02x}");
    }
    s
}

/// The TAP device name for the VM with `index`: `<prefix><index>`.
///
/// The prefix is cut short when needed so the name fits in
/// [`IFNAMSIZ_MAX`] bytes; the index is always kept whole.
pub fn tap_name(prefix: &str, index: u32) -> String {
    let idx = index.to_string();
    let room = IFNAMSIZ_MAX - idx.len();
    let mut cut = prefix.len().min(room);
    while !prefix.is_char_boundary(cut) {
        cut -= 1;
    }
    format!("{}{idx}", &prefix[..cut])
}

/// Whether `name` is a name [`tap_name`] gives for `prefix` and some index.
pub fn is_tap_name(prefix: &str, name: &str) -> bool {
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    // The prefix may itself end in digits, so try every split.
    (1..=digits).any(|n| {
        let idx = &name[name.len() - n..];
        (idx == "0" || !idx.starts_with('0'))
            && idx
                .parse::<u32>()
                .is_ok_and(|i| tap_name(prefix, i) == name)
    })
}

/// The guest kernel's `ip=` argument for static configuration without DHCP:
/// `ip=<client>::<gateway>:<netmask>:<hostname>:<device>:off`.
pub fn kernel_ip_arg(lease: &Lease, hostname: &str, device: &str) -> String {
    format!(
        "ip={}::{}:{}:{}:{}:off",
        lease.ip.addr(),
        lease.gateway,
        lease.netmask(),
        hostname,
        device
    )
}

/// [`kernel_ip_arg`] with up to two DNS servers appended
/// (`...:off:<dns0>:<dns1>`), which the kernel exposes in
/// `/proc/net/pnp`. Extra servers are ignored.
pub fn kernel_ip_arg_with_dns(
    lease: &Lease,
    hostname: &str,
    device: &str,
    dns: &[Ipv4Addr],
) -> String {
    let mut arg = kernel_ip_arg(lease, hostname, device);
    for server in dns.iter().take(2) {
        let _ = write!(arg, ":{server}");
    }
    arg
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lease(ip: &str, gw: &str) -> Lease {
        Lease {
            ip: ip.parse().unwrap(),
            gateway: gw.parse().unwrap(),
        }
    }

    #[test]
    fn mac_is_stable_unicast_and_local() {
        let a = mac_for("sbox", "sbox-1");
        assert_eq!(a, mac_for("sbox", "sbox-1"));
        assert_ne!(a, mac_for("sbox", "sbox-2"));
        assert_ne!(a, mac_for("sbox2", "sbox-1"));
        // The separator keeps ("ab","c") and ("a","bc") apart.
        assert_ne!(mac_for("ab", "c"), mac_for("a", "bc"));
        for i in 0..500 {
            let m = mac_for("g", &format!("g-{i}"));
            assert_eq!(m[0] & 0x01, 0, "multicast bit set");
            assert_eq!(m[0] & 0x02, 0x02, "locally administered bit clear");
        }
    }

    #[test]
    fn mac_format() {
        assert_eq!(
            mac_to_string(&[0x02, 0xab, 0x00, 0x1, 0xff, 0x10]),
            "02:ab:00:01:ff:10"
        );
    }

    #[test]
    fn tap_names() {
        assert_eq!(tap_name("vm", 0), "vm0");
        assert_eq!(tap_name("sbox", 12), "sbox12");
        assert_eq!(tap_name("abcdefghijklmn", 1), "abcdefghijklmn1");
        assert_eq!(tap_name("abcdefghijklmn", 12), "abcdefghijklm12");
        assert_eq!(tap_name("abcdefghijklmn", u32::MAX), "abcde4294967295");
        assert_eq!(tap_name("", 3), "3");
        // Multi-byte characters are never split.
        let n = tap_name("ééééééé", 10);
        assert!(n.len() <= IFNAMSIZ_MAX);
        assert_eq!(n, "éééééé10");
        for i in [0, 9, 10, 99, 1000, 65535, u32::MAX] {
            assert!(tap_name("a-very-long-prefix", i).len() <= IFNAMSIZ_MAX);
        }
    }

    #[test]
    fn recognises_tap_names() {
        assert!(is_tap_name("sbox", "sbox1"));
        assert!(is_tap_name("sbox", "sbox0"));
        assert!(is_tap_name("sbox", "sbox123"));
        assert!(is_tap_name("adm1", "adm12"));
        assert!(is_tap_name("abcdefghijklmn", "abcdefghijklm12"));
        assert!(!is_tap_name("sbox", "sbox"));
        assert!(!is_tap_name("sbox", "sbox01"));
        assert!(!is_tap_name("sbox", "sboxa1"));
        assert!(!is_tap_name("sbox", "sbo1"));
        assert!(!is_tap_name("sbox", "brsbox0"));
        assert!(!is_tap_name("a", "ab1"));
        assert!(!is_tap_name("sbox", "sbox99999999999"));
    }

    #[test]
    fn kernel_arg() {
        let l = lease("192.168.137.2/24", "192.168.137.1");
        assert_eq!(
            kernel_ip_arg(&l, "sbox-1", "eth0"),
            "ip=192.168.137.2::192.168.137.1:255.255.255.0:sbox-1:eth0:off"
        );
        let l = lease("169.254.40.6/30", "169.254.40.5");
        assert_eq!(
            kernel_ip_arg(&l, "iso-1", "eth0"),
            "ip=169.254.40.6::169.254.40.5:255.255.255.252:iso-1:eth0:off"
        );
        let dns = ["8.8.8.8", "1.1.1.1", "9.9.9.9"].map(|s| s.parse().unwrap());
        assert_eq!(
            kernel_ip_arg_with_dns(&l, "iso-1", "eth0", &dns),
            "ip=169.254.40.6::169.254.40.5:255.255.255.252:iso-1:eth0:off:8.8.8.8:1.1.1.1"
        );
        assert_eq!(
            kernel_ip_arg_with_dns(&l, "h", "eth0", &[]),
            kernel_ip_arg(&l, "h", "eth0")
        );
    }
}
