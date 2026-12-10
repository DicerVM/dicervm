//! End-to-end tests against the kernel. They need CAP_NET_ADMIN and
//! CAP_SYS_ADMIN, `nft` and `ip` on PATH, and they create bridges, TAPs,
//! namespaces and nftables chains, so they are `#[ignore]`d and refuse to run
//! outside a fresh network namespace (one with nothing but `lo`).
//!
//! Rootless, in a throwaway user + network + mount namespace:
//!
//! ```sh
//! unshare -rnm sh -c 'mount -t tmpfs tmpfs /run && cargo test -p dicer-net -- --ignored --test-threads=1'
//! ```
//!
//! Or as root (`/run/netns` of the real host is used for named namespaces,
//! but links and rules stay inside the new network namespace):
//!
//! ```sh
//! sudo -E unshare -n cargo test -p dicer-net -- --ignored --test-threads=1
//! ```

use std::net::Ipv4Addr;
use std::process::Command;

use dicer_net::{HostNetwork, Ipam, Mode, NetworkSpec, VmIface};
use serde_json::Value;

fn run_json(cmd: &str, args: &[&str]) -> Value {
    let out = Command::new(cmd).args(args).output().expect("spawn");
    assert!(
        out.status.success(),
        "{cmd} {args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap_or(Value::Null)
}

fn links(ns: Option<&str>) -> Vec<Value> {
    let v = match ns {
        Some(ns) => run_json("ip", &["-n", ns, "-j", "-d", "addr", "show"]),
        None => run_json("ip", &["-j", "-d", "addr", "show"]),
    };
    v.as_array().cloned().unwrap_or_default()
}

fn link<'a>(links: &'a [Value], name: &str) -> Option<&'a Value> {
    links.iter().find(|l| l["ifname"] == name)
}

fn has_addr(l: &Value, ip: &str, prefix: u64) -> bool {
    l["addr_info"]
        .as_array()
        .unwrap()
        .iter()
        .any(|a| a["local"] == ip && a["prefixlen"] == prefix)
}

fn chains() -> Vec<String> {
    let out = Command::new("nft")
        .args(["-j", "list", "table", "ip", "dicer"])
        .output()
        .unwrap();
    if !out.status.success() {
        return vec![];
    }
    let v: Value = serde_json::from_slice(&out.stdout).unwrap();
    v["nftables"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|o| {
            o.get("chain")
                .map(|c| c["name"].as_str().unwrap().to_string())
        })
        .collect()
}

fn rule_count(chain: &str) -> usize {
    let v = run_json("nft", &["-j", "list", "chain", "ip", "dicer", chain]);
    v["nftables"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|o| o.get("rule").is_some())
        .count()
}

/// Linux `EINVAL`, what Firecracker reports as "Invalid TUN/TAP Backend".
const EINVAL: i32 = 22;

fn require_fresh_netns() {
    let l = links(None);
    let names: Vec<_> = l.iter().map(|l| l["ifname"].as_str().unwrap()).collect();
    assert!(
        names.iter().all(|n| *n == "lo"),
        "refusing to run outside a fresh network namespace (found {names:?}); see the module docs"
    );
}

fn spec(group: &str, mode: Mode) -> NetworkSpec {
    NetworkSpec {
        group: group.into(),
        mode,
        parent: String::new(),
        bridge: format!("br{group}"),
        tap_prefix: group.into(),
        gateway: match mode {
            Mode::Bridge | Mode::Macvtap => Some("192.168.137.1/24".parse().unwrap()),
            Mode::Isolated => None,
        },
        range: None,
        addresses: vec![],
        allow: vec![],
        drop: vec!["10.0.0.0/8".parse().unwrap()],
        dns_servers: vec![],
    }
}

#[tokio::test]
#[ignore = "needs CAP_NET_ADMIN in a fresh network namespace"]
async fn bridge_mode_end_to_end() {
    require_fresh_netns();
    let net = HostNetwork::new().await.unwrap();
    let s = spec("tb", Mode::Bridge);

    net.ensure_group(&s).await.unwrap();
    net.ensure_group(&s).await.unwrap(); // idempotent
    let l = links(None);
    let br = link(&l, "brtb").expect("bridge");
    assert!(has_addr(br, "192.168.137.1", 24));
    assert_eq!(rule_count("nat-tb"), 1);
    assert_eq!(
        std::fs::read_to_string("/proc/sys/net/ipv4/ip_forward")
            .unwrap()
            .trim(),
        "1"
    );

    let mut ipam = Ipam::new(&s, []).unwrap();
    let lease = ipam.allocate(None).unwrap();
    let tap = dicer_net::tap_name(&s.tap_prefix, 0);
    let iface = net.create_vm_iface(&s, &tap, "tb-1", &lease).await.unwrap();
    let again = net.create_vm_iface(&s, &tap, "tb-1", &lease).await.unwrap();
    assert_eq!(iface, again);
    assert_eq!(iface.netns, None);
    assert_eq!(iface.mac, dicer_net::mac_for("tb", "tb-1"));

    let l = links(None);
    let t = link(&l, &tap).expect("tap");
    assert_eq!(t["master"], "brtb");
    assert_eq!(t["linkinfo"]["info_kind"], "tun");
    assert_eq!(t["linkinfo"]["info_data"]["type"], "tap");
    assert_eq!(t["linkinfo"]["info_data"]["pi"], false);
    assert_eq!(t["linkinfo"]["info_data"]["multi_queue"], false);
    assert_eq!(t["linkinfo"]["info_data"]["persist"], true);
    assert_eq!(t["linkinfo"]["info_data"]["user"], "root");
    assert_eq!(rule_count(&format!("vm-{tap}")), 1);

    net.delete_vm_iface(&iface).await.unwrap();
    net.delete_vm_iface(&iface).await.unwrap(); // idempotent
    assert!(link(&links(None), &tap).is_none());
    assert!(!chains().contains(&format!("vm-{tap}")));

    net.teardown_group(&s).await.unwrap();
    net.teardown_group(&s).await.unwrap();
    assert!(link(&links(None), "brtb").is_none());
    assert!(!chains().contains(&"nat-tb".to_string()));
}

#[tokio::test]
#[ignore = "needs CAP_NET_ADMIN + CAP_SYS_ADMIN in a fresh network namespace"]
async fn isolated_mode_end_to_end() {
    require_fresh_netns();
    let net = HostNetwork::new().await.unwrap();
    let mut s = spec("ti", Mode::Isolated);
    s.range = Some((
        Ipv4Addr::new(169, 254, 100, 0),
        Ipv4Addr::new(169, 254, 103, 255),
    ));
    s.allow = vec![
        "1.1.1.0/24".parse().unwrap(),
        "192.168.222.1:3128".parse().unwrap(),
    ];

    net.ensure_group(&s).await.unwrap();
    let mut ipam = Ipam::new(&s, []).unwrap();
    let lease = ipam.allocate(None).unwrap();
    assert_eq!(lease.gateway, Ipv4Addr::new(169, 254, 100, 1));
    let tap = dicer_net::tap_name(&s.tap_prefix, 0);

    let iface: VmIface = net.create_vm_iface(&s, &tap, "ti-1", &lease).await.unwrap();
    let iface2 = net.create_vm_iface(&s, &tap, "ti-1", &lease).await.unwrap();
    assert_eq!(iface, iface2);
    let ns = iface.netns.clone().expect("netns");
    assert!(iface.netns_path().unwrap().exists());

    // Host side: veth named like the TAP, holding the gateway /30.
    let l = links(None);
    let host = link(&l, &tap).expect("host veth");
    assert_eq!(host["linkinfo"]["info_kind"], "veth");
    assert!(has_addr(host, "169.254.100.1", 30));

    // Namespace side: TAP and veth0 bridged on br0.
    let l = links(Some(&ns));
    let t = link(&l, &tap).expect("tap in netns");
    assert_eq!(t["linkinfo"]["info_kind"], "tun");
    assert_eq!(t["master"], "br0");
    assert_eq!(link(&l, "veth0").expect("veth0")["master"], "br0");
    assert_eq!(l.len(), 4, "lo, br0, tap, veth0: {l:#?}");

    // Firecracker must be able to attach to the TAP from inside the
    // namespace, and must not from the host, where the name is the veth.
    let path = iface.netns_path().unwrap();
    let t2 = tap.clone();
    let inside = std::thread::spawn(move || {
        dicer_net::netns_enter(&path).unwrap();
        dicer_net::attach_like_firecracker(&t2).map(drop)
    })
    .join()
    .unwrap();
    inside.expect("attaching to the TAP inside the namespace");
    let outside = dicer_net::attach_like_firecracker(&tap).unwrap_err();
    assert_eq!(outside.raw_os_error(), Some(EINVAL), "{outside}");

    // isolation + allow(port) + allow + drop + dns(2) + deny-rest
    let chain = format!("vm-{tap}");
    assert_eq!(rule_count(&chain), 7);
    // The kernel accepted the port rule, and it comes before the
    // less specific drop.
    let out = Command::new("nft")
        .args(["list", "chain", "ip", "dicer", &chain])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let port_rule = text
        .find("th dport 3128 accept")
        .unwrap_or_else(|| panic!("no port rule in:\n{text}"));
    let drop_rule = text.find("10.0.0.0/8 drop").expect("drop rule");
    assert!(port_rule < drop_rule, "{text}");
    // The same policy guards the host's own addresses, without the
    // isolation rule.
    assert_eq!(rule_count(&format!("{chain}-in")), 6);

    net.delete_vm_iface(&iface).await.unwrap();
    net.delete_vm_iface(&iface).await.unwrap();
    assert!(link(&links(None), &tap).is_none());
    assert!(!iface.netns_path().unwrap().exists());
    assert!(!chains().contains(&format!("vm-{tap}")));
    assert!(!chains().contains(&format!("vm-{tap}-in")));

    net.teardown_group(&s).await.unwrap();
    assert!(!chains().contains(&"nat-ti".to_string()));
}

#[tokio::test]
#[ignore = "needs CAP_NET_ADMIN in a fresh network namespace"]
async fn macvtap_mode_end_to_end() {
    require_fresh_netns();
    // A dummy device stands in for the LAN interface.
    let ok = Command::new("ip")
        .args(["link", "add", "lan0", "type", "dummy"])
        .status()
        .unwrap();
    assert!(ok.success());
    Command::new("ip")
        .args(["link", "set", "lan0", "up"])
        .status()
        .unwrap();
    let net = HostNetwork::new().await.unwrap();
    let mut s = spec("tm", Mode::Macvtap);
    // No default route here, so the parent must be named.
    assert!(net.ensure_group(&s).await.is_err());
    s.parent = "lan0".into();
    net.ensure_group(&s).await.unwrap();
    assert!(chains().is_empty(), "no NAT in macvtap mode");

    let mut ipam = Ipam::new(&s, []).unwrap();
    let lease = ipam.allocate(None).unwrap();
    let tap = dicer_net::tap_name(&s.tap_prefix, 0);
    let iface = net.create_vm_iface(&s, &tap, "tm-1", &lease).await.unwrap();
    let again = net.create_vm_iface(&s, &tap, "tm-1", &lease).await.unwrap();
    assert_eq!(iface, again);
    assert_eq!(iface.netns, None);

    let l = links(None);
    let t = link(&l, &tap).expect("tap");
    assert_eq!(t["linkinfo"]["info_kind"], "tun");
    assert!(t.get("master").is_none());
    let mv_name = dicer_net::macvlan_name(&tap);
    let mv = link(&l, &mv_name).expect("macvlan");
    assert_eq!(mv["linkinfo"]["info_kind"], "macvlan");
    assert_eq!(mv["linkinfo"]["info_data"]["mode"], "bridge");
    assert_eq!(mv["link"], "lan0");
    assert_eq!(mv["address"], iface.mac_string());

    // One redirect filter on each side, even after re-creating.
    for (dev, to) in [(&tap, &mv_name), (&mv_name, &tap)] {
        let f = run_json("tc", &["-j", "filter", "show", "dev", dev, "ingress"]);
        let text = f.to_string();
        assert!(text.contains("mirred"), "{dev}: {text}");
        assert!(text.contains(to.as_str()), "{dev}: {text}");
        let with_actions = f
            .as_array()
            .unwrap()
            .iter()
            .filter(|e| e["options"]["actions"].is_array())
            .count();
        assert_eq!(with_actions, 1, "{dev}: {text}");
        assert!(
            f.as_array().unwrap().iter().all(|e| e["protocol"] == "all"),
            "{dev}: {text}"
        );
    }

    net.delete_vm_iface(&iface).await.unwrap();
    net.delete_vm_iface(&iface).await.unwrap();
    let l = links(None);
    assert!(link(&l, &tap).is_none());
    assert!(link(&l, &mv_name).is_none());
    net.teardown_group(&s).await.unwrap();
}
