//! nftables rules, built as data and applied with `nft -j`.
//!
//! Everything lives in one table, `ip dicer`, which nothing else touches.
//! Instead of sharing chains (and having to find and delete individual rules
//! later), every owner gets its own base chain:
//!
//! * `nat-<group>`: hook `postrouting`, masquerades traffic from the group's
//!   subnet to anywhere outside it.
//! * `vm-<tap>`: hook `forward`, the per-VM allow/drop policy (and, in
//!   isolated mode, the rule that keeps VMs apart).
//! * `vm-<tap>-in`: hook `input`, the same allow/drop policy for traffic the
//!   VM sends to the host's own addresses (such as a proxy bound to a dummy
//!   interface), which never passes `forward`.
//!
//! Each batch adds the table and chains (a no-op when they exist), flushes
//! them and adds their rules, so applying it twice leaves the same ruleset.
//! Deletion adds the chain first so it never fails on a missing chain.
//!
//! Note that an `accept` in one table does not override a `drop` in another:
//! if the host's own firewall drops forwarded traffic (Docker, ufw,
//! firewalld), it still has to let the VM subnets through.

use std::borrow::Cow;
use std::net::Ipv4Addr;

use ipnet::Ipv4Net;
use nftables::batch::Batch;
use nftables::expr::{
    Expression, Meta, MetaKey, NamedExpression, Payload, PayloadField, Prefix, SetItem,
};
use nftables::schema::{Chain, FlushObject, NfCmd, NfListObject, Nftables, Rule, Table};
use nftables::stmt::{Match, Operator, Statement};
use nftables::types::{NfChainPolicy, NfChainType, NfFamily, NfHook};

use crate::ipam::Lease;
use crate::{Mode, NetRule, NetworkSpec};

pub const TABLE: &str = "dicer";
pub const FAMILY: NfFamily = NfFamily::IP;
/// `srcnat` priority.
const NAT_PRIORITY: i32 = 100;
/// `filter` priority.
const FILTER_PRIORITY: i32 = 0;

pub fn nat_chain_name(group: &str) -> String {
    format!("nat-{group}")
}

pub fn vm_chain_name(tap: &str) -> String {
    format!("vm-{tap}")
}

pub fn vm_input_chain_name(tap: &str) -> String {
    format!("vm-{tap}-in")
}

/// How the per-VM chain recognises the VM's packets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum VmSelector {
    /// Bridge mode: they come in on the bridge with the VM's source address.
    Bridge { bridge: String, ip: Ipv4Addr },
    /// Isolated mode: they come in on the VM's own host-side veth.
    Veth { iface: String },
}

impl VmSelector {
    pub fn for_vm(spec: &NetworkSpec, tap: &str, lease: &Lease) -> Self {
        match spec.mode {
            Mode::Bridge | Mode::Macvtap => VmSelector::Bridge {
                bridge: spec.bridge.clone(),
                ip: lease.ip.addr(),
            },
            Mode::Isolated => VmSelector::Veth {
                iface: tap.to_string(),
            },
        }
    }

    fn statements(&self) -> Vec<Statement<'static>> {
        match self {
            VmSelector::Bridge { bridge, ip } => vec![
                eq(meta(MetaKey::Iifname), string(bridge)),
                eq(ip_field("saddr"), string(ip.to_string())),
            ],
            VmSelector::Veth { iface } => vec![eq(meta(MetaKey::Iifname), string(iface))],
        }
    }
}

fn string(s: impl Into<String>) -> Expression<'static> {
    Expression::String(Cow::Owned(s.into()))
}

fn meta(key: MetaKey) -> Expression<'static> {
    Expression::Named(NamedExpression::Meta(Meta { key }))
}

fn payload(protocol: &'static str, field: &'static str) -> Expression<'static> {
    Expression::Named(NamedExpression::Payload(Payload::PayloadField(
        PayloadField {
            protocol: protocol.into(),
            field: field.into(),
        },
    )))
}

fn ip_field(field: &'static str) -> Expression<'static> {
    payload("ip", field)
}

fn net(n: &Ipv4Net) -> Expression<'static> {
    let n = n.trunc();
    if n.prefix_len() == 32 {
        string(n.addr().to_string())
    } else {
        Expression::Named(NamedExpression::Prefix(Prefix {
            addr: Box::new(string(n.network().to_string())),
            len: u32::from(n.prefix_len()),
        }))
    }
}

fn eq(left: Expression<'static>, right: Expression<'static>) -> Statement<'static> {
    Statement::Match(Match {
        left,
        right,
        op: Operator::EQ,
    })
}

fn neq(left: Expression<'static>, right: Expression<'static>) -> Statement<'static> {
    Statement::Match(Match {
        left,
        right,
        op: Operator::NEQ,
    })
}

fn table() -> Table<'static> {
    Table {
        family: FAMILY,
        name: TABLE.into(),
        handle: None,
    }
}

fn base_chain(name: String, kind: NfChainType, hook: NfHook, prio: i32) -> Chain<'static> {
    Chain {
        family: FAMILY,
        table: TABLE.into(),
        name: name.into(),
        _type: Some(kind),
        hook: Some(hook),
        prio: Some(prio),
        policy: Some(NfChainPolicy::Accept),
        ..Default::default()
    }
}

fn plain_chain(name: String) -> Chain<'static> {
    Chain {
        family: FAMILY,
        table: TABLE.into(),
        name: name.into(),
        ..Default::default()
    }
}

fn rule(chain: &str, comment: &str, expr: Vec<Statement<'static>>) -> NfListObject<'static> {
    NfListObject::Rule(Rule {
        family: FAMILY,
        table: TABLE.into(),
        chain: chain.to_string().into(),
        expr: expr.into(),
        comment: Some(comment.to_string().into()),
        ..Default::default()
    })
}

/// Adds `chain`, empties it, then adds `rules`.
fn add_replace_chain(
    b: &mut Batch<'static>,
    chain: Chain<'static>,
    rules: Vec<NfListObject<'static>>,
) {
    b.add(NfListObject::Chain(chain.clone()));
    b.add_cmd(NfCmd::Flush(FlushObject::Chain(chain)));
    for r in rules {
        b.add(r);
    }
}

/// Adds `chain` (and the table), empties it, then adds `rules`.
fn replace_chain(chain: Chain<'static>, rules: Vec<NfListObject<'static>>) -> Nftables<'static> {
    let mut b = Batch::new();
    b.add(NfListObject::Table(table()));
    add_replace_chain(&mut b, chain, rules);
    b.to_nftables()
}

/// Deletes `name`, adding it first so that this never fails.
fn add_delete_chain(b: &mut Batch<'static>, name: String) {
    b.add(NfListObject::Chain(plain_chain(name.clone())));
    // A chain cannot be deleted while it holds rules.
    b.add_cmd(NfCmd::Flush(FlushObject::Chain(plain_chain(name.clone()))));
    b.delete(NfListObject::Chain(plain_chain(name)));
}

/// Deletes `name` without failing when it (or the table) is missing.
fn delete_chain(name: String) -> Nftables<'static> {
    let mut b = Batch::new();
    b.add(NfListObject::Table(table()));
    add_delete_chain(&mut b, name);
    b.to_nftables()
}

/// The group's NAT chain: masquerade everything from `subnet` that leaves it.
pub fn group_ruleset(group: &str, subnet: Ipv4Net) -> Nftables<'static> {
    let chain = nat_chain_name(group);
    let comment = format!("dicer group {group}");
    let rules = vec![rule(
        &chain,
        &comment,
        vec![
            eq(ip_field("saddr"), net(&subnet)),
            neq(ip_field("daddr"), net(&subnet)),
            Statement::Masquerade(None),
        ],
    )];
    replace_chain(
        base_chain(chain, NfChainType::NAT, NfHook::Postrouting, NAT_PRIORITY),
        rules,
    )
}

pub fn group_teardown(group: &str) -> Nftables<'static> {
    delete_chain(nat_chain_name(group))
}

/// `meta l4proto { tcp, udp } th dport <port>`.
fn port_match(port: u16) -> [Statement<'static>; 2] {
    [
        Statement::Match(Match {
            left: meta(MetaKey::L4proto),
            right: Expression::Named(NamedExpression::Set(vec![
                SetItem::Element(string("tcp")),
                SetItem::Element(string("udp")),
            ])),
            op: Operator::EQ,
        }),
        eq(payload("th", "dport"), Expression::Number(u32::from(port))),
    ]
}

/// The rule bodies (without verdict bookkeeping) of one VM's policy chain,
/// in order:
///
/// 1. isolated mode: drop traffic to the rest of the group's subnet;
/// 2. the `allow` (accept) and `drop` entries, most specific first: longer
///    prefixes before shorter ones, and at the same prefix an entry with a
///    port before one without. At equal specificity `drop` goes first. So
///    `drop: [0.0.0.0/0]` with `allow: [192.168.222.1:3128]` lets the VM
///    reach only that port, and `allow: [10.0.0.0/8]` with
///    `drop: [10.1.0.0/16]` carves a hole out of the allowed range;
/// 3. when `allow` is set: accept DNS (tcp/udp 53) to the guest's DNS
///    servers (unless a `drop` entry already matched), then drop everything
///    else.
///
/// An entry's port matches both TCP and UDP. With neither list set,
/// everything is accepted.
pub fn vm_policy_rules(
    selector: &VmSelector,
    isolated_subnet: Option<Ipv4Net>,
    allow: &[NetRule],
    drop: &[NetRule],
    dns: &[Ipv4Addr],
) -> Vec<Vec<Statement<'static>>> {
    let with = |extra: Vec<Statement<'static>>| {
        let mut v = selector.statements();
        v.extend(extra);
        v
    };
    let mut rules = Vec::new();
    if let Some(subnet) = isolated_subnet {
        rules.push(with(vec![
            eq(ip_field("daddr"), net(&subnet)),
            Statement::Drop(None),
        ]));
    }
    let mut entries: Vec<(&NetRule, bool)> = drop
        .iter()
        .map(|r| (r, false))
        .chain(allow.iter().map(|r| (r, true)))
        .collect();
    // Stable: equal specificity keeps drops (listed first) ahead of allows.
    entries.sort_by_key(|(r, _)| std::cmp::Reverse(r.specificity()));
    for (r, accept) in entries {
        let mut body = vec![eq(ip_field("daddr"), net(&r.net))];
        if let Some(port) = r.port {
            body.extend(port_match(port));
        }
        body.push(if accept {
            Statement::Accept(None)
        } else {
            Statement::Drop(None)
        });
        rules.push(with(body));
    }
    if !allow.is_empty() {
        for server in dns {
            let mut body = vec![eq(ip_field("daddr"), string(server.to_string()))];
            body.extend(port_match(53));
            body.push(Statement::Accept(None));
            rules.push(with(body));
        }
        rules.push(with(vec![Statement::Drop(None)]));
    }
    rules
}

/// One VM's policy chains, built from `spec` (whose `allow` and `drop`
/// should already carry any per-VM override): `vm-<tap>` on `forward` and
/// `vm-<tap>-in` on `input` (the same policy, without the VM-to-VM rule,
/// which in isolated mode would also cut the VM off from its gateway).
pub fn vm_ruleset(spec: &NetworkSpec, tap: &str, lease: &Lease) -> Nftables<'static> {
    let comment = format!("dicer vm {tap} ({})", spec.group);
    let selector = VmSelector::for_vm(spec, tap, lease);
    let isolated = match spec.mode {
        Mode::Isolated => spec.subnet().ok(),
        Mode::Bridge | Mode::Macvtap => None,
    };
    let dns = spec.effective_dns();
    let mut b = Batch::new();
    b.add(NfListObject::Table(table()));
    for (chain, hook, isolated) in [
        (vm_chain_name(tap), NfHook::Forward, isolated),
        (vm_input_chain_name(tap), NfHook::Input, None),
    ] {
        let rules = vm_policy_rules(&selector, isolated, &spec.allow, &spec.drop, &dns)
            .into_iter()
            .map(|r| rule(&chain, &comment, r))
            .collect();
        add_replace_chain(
            &mut b,
            base_chain(chain, NfChainType::Filter, hook, FILTER_PRIORITY),
            rules,
        );
    }
    b.to_nftables()
}

/// The chains in `chains` (names in the `dicer` table) that belong to the
/// group: its NAT chain and the policy chains of TAPs named with
/// `tap_prefix`.
pub fn group_chains(group: &str, tap_prefix: &str, chains: &[String]) -> Vec<String> {
    let nat = nat_chain_name(group);
    chains
        .iter()
        .filter(|c| {
            **c == nat
                || c.strip_prefix("vm-")
                    .map(|t| t.strip_suffix("-in").unwrap_or(t))
                    .is_some_and(|tap| crate::is_tap_name(tap_prefix, tap))
        })
        .cloned()
        .collect()
}

/// Deletes the chain `name` from the `dicer` table, if it is there.
pub fn chain_teardown(name: &str) -> Nftables<'static> {
    delete_chain(name.to_string())
}

pub fn vm_teardown(tap: &str) -> Nftables<'static> {
    let mut b = Batch::new();
    b.add(NfListObject::Table(table()));
    add_delete_chain(&mut b, vm_chain_name(tap));
    add_delete_chain(&mut b, vm_input_chain_name(tap));
    b.to_nftables()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    fn spec(mode: Mode) -> NetworkSpec {
        NetworkSpec {
            group: "sbox".into(),
            mode,
            parent: String::new(),
            bridge: "brvm0".into(),
            tap_prefix: "vm".into(),
            gateway: Some("192.168.137.1/24".parse().unwrap()),
            range: None,
            addresses: vec![],
            allow: vec![],
            drop: vec![],
            dns_servers: vec![],
        }
    }

    fn lease(ip: &str, gw: &str) -> Lease {
        Lease {
            ip: ip.parse().unwrap(),
            gateway: gw.parse().unwrap(),
        }
    }

    fn cmds(n: &Nftables) -> Vec<Value> {
        let v = serde_json::to_value(n).unwrap();
        v["nftables"].as_array().unwrap().clone()
    }

    /// The rules of every chain but the `-in` ones.
    fn rules(n: &Nftables) -> Vec<Value> {
        chain_rules(n, false)
    }

    fn chain_rules(n: &Nftables, input: bool) -> Vec<Value> {
        cmds(n)
            .into_iter()
            .filter_map(|c| c.get("add").and_then(|a| a.get("rule")).cloned())
            .filter(|r| r["chain"].as_str().unwrap().ends_with("-in") == input)
            .map(|r| r["expr"].clone())
            .collect()
    }

    #[test]
    fn input_chain_mirrors_the_policy() {
        let mut s = spec(Mode::Isolated);
        s.gateway = None;
        s.drop = vec!["0.0.0.0/0".parse().unwrap()];
        s.allow = vec!["192.168.222.1:3128".parse().unwrap()];
        let n = vm_ruleset(&s, "vm7", &lease("169.254.40.6/30", "169.254.40.5"));
        let c = cmds(&n);
        let chains: Vec<_> = c
            .iter()
            .filter_map(|c| c.get("add").and_then(|a| a.get("chain")))
            .map(|c| (c["name"].clone(), c["hook"].clone()))
            .collect();
        assert_eq!(
            chains,
            [
                (json!("vm-vm7"), json!("forward")),
                (json!("vm-vm7-in"), json!("input"))
            ]
        );
        let fwd = rules(&n);
        let inp = chain_rules(&n, true);
        // The same policy, minus the VM-to-VM isolation rule.
        assert_eq!(fwd.len(), inp.len() + 1);
        assert_eq!(&fwd[1..], &inp[..]);
        assert_eq!(inp[0][3]["match"]["right"], 3128);

        let verbs: Vec<_> = cmds(&vm_teardown("vm7"))
            .iter()
            .filter_map(|c| c.get("delete").map(|d| d["chain"]["name"].clone()))
            .collect();
        assert_eq!(verbs, [json!("vm-vm7"), json!("vm-vm7-in")]);
    }

    #[test]
    fn group_nat_batch() {
        let n = group_ruleset("sbox", "192.168.137.0/24".parse().unwrap());
        let c = cmds(&n);
        assert_eq!(
            c[0],
            json!({"add": {"table": {"family": "ip", "name": "dicer"}}})
        );
        assert_eq!(
            c[1],
            json!({"add": {"chain": {"family": "ip", "table": "dicer", "name": "nat-sbox",
                "type": "nat", "hook": "postrouting", "prio": 100, "policy": "accept"}}})
        );
        assert_eq!(c[2]["flush"]["chain"]["name"], "nat-sbox");
        assert_eq!(c.len(), 4);
        assert_eq!(c[3]["add"]["rule"]["comment"], "dicer group sbox");
        let prefix = json!({"prefix": {"addr": "192.168.137.0", "len": 24}});
        assert_eq!(
            rules(&n)[0],
            json!([
                {"match": {"left": {"payload": {"protocol": "ip", "field": "saddr"}}, "right": prefix, "op": "=="}},
                {"match": {"left": {"payload": {"protocol": "ip", "field": "daddr"}}, "right": prefix, "op": "!="}},
                {"masquerade": null}
            ])
        );
    }

    #[test]
    fn teardown_is_add_flush_delete() {
        let c = cmds(&group_teardown("sbox"));
        let verbs: Vec<_> = c
            .iter()
            .map(|c| c.as_object().unwrap().keys().next().unwrap().clone())
            .collect();
        assert_eq!(verbs, ["add", "add", "flush", "delete"]);
        assert_eq!(
            c[3],
            json!({"delete": {"chain": {"family": "ip", "table": "dicer", "name": "nat-sbox"}}})
        );
        assert_eq!(
            cmds(&vm_teardown("vm3"))[3]["delete"]["chain"]["name"],
            "vm-vm3"
        );
    }

    #[test]
    fn bridge_vm_without_policy_has_empty_chain() {
        let n = vm_ruleset(
            &spec(Mode::Bridge),
            "vm1",
            &lease("192.168.137.2/24", "192.168.137.1"),
        );
        let c = cmds(&n);
        assert_eq!(c[1]["add"]["chain"]["hook"], "forward");
        assert_eq!(c[1]["add"]["chain"]["type"], "filter");
        assert_eq!(c[1]["add"]["chain"]["name"], "vm-vm1");
        assert!(rules(&n).is_empty());
    }

    #[test]
    fn bridge_vm_drop_only() {
        let mut s = spec(Mode::Bridge);
        s.drop = vec!["10.0.0.0/8".parse().unwrap(), "1.2.3.4/32".parse().unwrap()];
        let r = rules(&vm_ruleset(
            &s,
            "vm1",
            &lease("192.168.137.2/24", "192.168.137.1"),
        ));
        assert_eq!(r.len(), 2);
        let sel = json!([
            {"match": {"left": {"meta": {"key": "iifname"}}, "right": "brvm0", "op": "=="}},
            {"match": {"left": {"payload": {"protocol": "ip", "field": "saddr"}}, "right": "192.168.137.2", "op": "=="}},
        ]);
        assert_eq!(r[0][0], sel[0]);
        assert_eq!(r[0][1], sel[1]);
        // Most specific first.
        assert_eq!(r[0][2]["match"]["right"], "1.2.3.4");
        assert_eq!(
            r[1][2]["match"]["right"],
            json!({"prefix": {"addr": "10.0.0.0", "len": 8}})
        );
        assert_eq!(r[1][3], json!({"drop": null}));
        // Everything else falls through to the accept policy.
        assert!(
            r.iter()
                .all(|rule| rule.as_array().unwrap().last().unwrap() == &json!({"drop": null}))
        );
    }

    #[test]
    fn isolated_vm_allow_only() {
        let mut s = spec(Mode::Isolated);
        s.gateway = None;
        s.allow = vec!["140.82.112.0/20".parse().unwrap()];
        s.dns_servers = vec!["9.9.9.9".parse().unwrap()];
        let subnet = s.subnet().unwrap();
        let r = rules(&vm_ruleset(
            &s,
            "vm7",
            &lease("169.254.40.6/30", "169.254.40.5"),
        ));
        assert_eq!(r.len(), 4, "{r:#?}");
        let iif =
            json!({"match": {"left": {"meta": {"key": "iifname"}}, "right": "vm7", "op": "=="}});
        for rule in &r {
            assert_eq!(rule[0], iif);
        }
        // 1. VM-to-VM isolation.
        assert_eq!(
            r[0][1]["match"]["right"],
            json!({"prefix": {"addr": subnet.network().to_string(), "len": 22}})
        );
        assert_eq!(r[0][2], json!({"drop": null}));
        // 2. The allow list.
        assert_eq!(
            r[1][1]["match"]["right"],
            json!({"prefix": {"addr": "140.82.112.0", "len": 20}})
        );
        assert_eq!(r[1][2], json!({"accept": null}));
        // 3. DNS.
        assert_eq!(r[2][1]["match"]["right"], "9.9.9.9");
        assert_eq!(r[2][2]["match"]["right"], json!({"set": ["tcp", "udp"]}));
        assert_eq!(
            r[2][3]["match"]["left"],
            json!({"payload": {"protocol": "th", "field": "dport"}})
        );
        assert_eq!(r[2][3]["match"]["right"], 53);
        assert_eq!(r[2][4], json!({"accept": null}));
        // 4. Deny the rest.
        assert_eq!(r[3], json!([iif, {"drop": null}]));
    }

    #[test]
    fn drop_then_allow_then_deny() {
        let sel = VmSelector::Veth { iface: "t".into() };
        let r = vm_policy_rules(
            &sel,
            None,
            &["10.0.0.0/8".parse().unwrap()],
            &["10.1.0.0/16".parse().unwrap()],
            &[],
        );
        let r = serde_json::to_value(&r).unwrap();
        assert_eq!(r[0][1]["match"]["right"]["prefix"]["addr"], "10.1.0.0");
        assert_eq!(r[0][2], json!({"drop": null}));
        assert_eq!(r[1][1]["match"]["right"]["prefix"]["addr"], "10.0.0.0");
        assert_eq!(r[1][2], json!({"accept": null}));
        assert_eq!(r[2][1], json!({"drop": null}));
        assert_eq!(r.as_array().unwrap().len(), 3);
    }

    #[test]
    fn port_allow_beats_drop_everything() {
        let sel = VmSelector::Veth { iface: "t".into() };
        let allow: Vec<NetRule> = ["192.168.222.1:3128", "192.168.222.1:3129"]
            .map(|s| s.parse().unwrap())
            .to_vec();
        let drop: Vec<NetRule> = vec!["0.0.0.0/0".parse().unwrap()];
        let r = vm_policy_rules(&sel, None, &allow, &drop, &["127.0.0.1".parse().unwrap()]);
        let r = serde_json::to_value(&r).unwrap();
        let r = r.as_array().unwrap();
        assert_eq!(r.len(), 5, "{r:#?}");
        for (i, port) in [(0, 3128), (1, 3129)] {
            assert_eq!(r[i][1]["match"]["right"], "192.168.222.1");
            assert_eq!(r[i][2]["match"]["right"], json!({"set": ["tcp", "udp"]}));
            assert_eq!(r[i][3]["match"]["right"], port);
            assert_eq!(r[i][4], json!({"accept": null}));
        }
        // Then everything else (DNS included) is dropped.
        assert_eq!(
            r[2][1]["match"]["right"],
            json!({"prefix": {"addr": "0.0.0.0", "len": 0}})
        );
        assert_eq!(r[2][2], json!({"drop": null}));
        assert_eq!(r[3][1]["match"]["right"], "127.0.0.1");
        assert_eq!(r[4][1], json!({"drop": null}));
    }

    #[test]
    fn port_drop_inside_allowed_range() {
        let sel = VmSelector::Veth { iface: "t".into() };
        let r = vm_policy_rules(
            &sel,
            None,
            &["10.0.0.5/32".parse().unwrap()],
            &["10.0.0.5:25".parse().unwrap()],
            &[],
        );
        let r = serde_json::to_value(&r).unwrap();
        assert_eq!(r[0][3]["match"]["right"], 25);
        assert_eq!(r[0][4], json!({"drop": null}));
        assert_eq!(r[1][2], json!({"accept": null}));
    }

    #[test]
    fn batch_roundtrips_through_the_schema() {
        let mut s = spec(Mode::Isolated);
        s.allow = vec!["1.1.1.1/32".parse().unwrap()];
        let n = vm_ruleset(&s, "vm1", &lease("169.254.40.6/30", "169.254.40.5"));
        let text = serde_json::to_string(&n).unwrap();
        let back: Nftables = serde_json::from_str(&text).unwrap();
        assert_eq!(back, n);
    }

    #[test]
    fn picks_the_groups_chains() {
        let chains: Vec<String> = [
            "nat-adm",
            "nat-sbox",
            "vm-adm1",
            "vm-adm1-in",
            "vm-adm12",
            "vm-sbox1",
            "vm-admx",
            "vm-admx-in",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            group_chains("adm", "adm", &chains),
            vec!["nat-adm", "vm-adm1", "vm-adm1-in", "vm-adm12"]
        );
        assert_eq!(group_chains("other", "o", &chains), Vec::<String>::new());
    }
}
