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
//!
//! Each batch adds the table and chain (a no-op when they exist), flushes the
//! chain and adds its rules, so applying it twice leaves the same ruleset.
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
use crate::{Mode, NetworkSpec};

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

/// Adds `chain` (and the table), empties it, then adds `rules`.
fn replace_chain(chain: Chain<'static>, rules: Vec<NfListObject<'static>>) -> Nftables<'static> {
    let mut b = Batch::new();
    b.add(NfListObject::Table(table()));
    b.add(NfListObject::Chain(chain.clone()));
    b.add_cmd(NfCmd::Flush(FlushObject::Chain(chain)));
    for r in rules {
        b.add(r);
    }
    b.to_nftables()
}

/// Deletes `name` without failing when it (or the table) is missing.
fn delete_chain(name: String) -> Nftables<'static> {
    let mut b = Batch::new();
    b.add(NfListObject::Table(table()));
    b.add(NfListObject::Chain(plain_chain(name.clone())));
    // A chain cannot be deleted while it holds rules.
    b.add_cmd(NfCmd::Flush(FlushObject::Chain(plain_chain(name.clone()))));
    b.delete(NfListObject::Chain(plain_chain(name)));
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

/// The rule bodies (without verdict bookkeeping) of one VM's policy chain,
/// in order:
///
/// 1. isolated mode: drop traffic to the rest of the group's subnet;
/// 2. drop each `drop` CIDR;
/// 3. when `allow` is set: accept DNS (tcp/udp 53) to the guest's DNS
///    servers, accept each `allow` CIDR, drop everything else.
///
/// With neither list set, everything is accepted.
pub fn vm_policy_rules(
    selector: &VmSelector,
    isolated_subnet: Option<Ipv4Net>,
    allow: &[Ipv4Net],
    drop: &[Ipv4Net],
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
    for d in drop {
        rules.push(with(vec![
            eq(ip_field("daddr"), net(d)),
            Statement::Drop(None),
        ]));
    }
    if !allow.is_empty() {
        for server in dns {
            rules.push(with(vec![
                eq(ip_field("daddr"), string(server.to_string())),
                Statement::Match(Match {
                    left: meta(MetaKey::L4proto),
                    right: Expression::Named(NamedExpression::Set(vec![
                        SetItem::Element(string("tcp")),
                        SetItem::Element(string("udp")),
                    ])),
                    op: Operator::EQ,
                }),
                eq(payload("th", "dport"), Expression::Number(53)),
                Statement::Accept(None),
            ]));
        }
        for a in allow {
            rules.push(with(vec![
                eq(ip_field("daddr"), net(a)),
                Statement::Accept(None),
            ]));
        }
        rules.push(with(vec![Statement::Drop(None)]));
    }
    rules
}

/// One VM's forward-policy chain, built from `spec` (whose `allow` and
/// `drop` should already carry any per-VM override).
pub fn vm_ruleset(spec: &NetworkSpec, tap: &str, lease: &Lease) -> Nftables<'static> {
    let chain = vm_chain_name(tap);
    let comment = format!("dicer vm {tap} ({})", spec.group);
    let selector = VmSelector::for_vm(spec, tap, lease);
    let isolated = match spec.mode {
        Mode::Isolated => spec.subnet().ok(),
        Mode::Bridge | Mode::Macvtap => None,
    };
    let rules = vm_policy_rules(
        &selector,
        isolated,
        &spec.allow,
        &spec.drop,
        &spec.effective_dns(),
    )
    .into_iter()
    .map(|r| rule(&chain, &comment, r))
    .collect();
    replace_chain(
        base_chain(chain, NfChainType::Filter, NfHook::Forward, FILTER_PRIORITY),
        rules,
    )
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
    delete_chain(vm_chain_name(tap))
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

    fn rules(n: &Nftables) -> Vec<Value> {
        cmds(n)
            .into_iter()
            .filter_map(|c| c.get("add").and_then(|a| a.get("rule")).cloned())
            .map(|r| r["expr"].clone())
            .collect()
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
        assert_eq!(
            r[0][2]["match"]["right"],
            json!({"prefix": {"addr": "10.0.0.0", "len": 8}})
        );
        assert_eq!(r[0][3], json!({"drop": null}));
        assert_eq!(r[1][2]["match"]["right"], "1.2.3.4");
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
        // 2. DNS.
        assert_eq!(r[1][1]["match"]["right"], "9.9.9.9");
        assert_eq!(r[1][2]["match"]["right"], json!({"set": ["tcp", "udp"]}));
        assert_eq!(
            r[1][3]["match"]["left"],
            json!({"payload": {"protocol": "th", "field": "dport"}})
        );
        assert_eq!(r[1][3]["match"]["right"], 53);
        assert_eq!(r[1][4], json!({"accept": null}));
        // 3. The allow list.
        assert_eq!(
            r[2][1]["match"]["right"],
            json!({"prefix": {"addr": "140.82.112.0", "len": 20}})
        );
        assert_eq!(r[2][2], json!({"accept": null}));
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
            "nat-adm", "nat-sbox", "vm-adm1", "vm-adm12", "vm-sbox1", "vm-admx",
        ]
        .map(String::from)
        .to_vec();
        assert_eq!(
            group_chains("adm", "adm", &chains),
            vec!["nat-adm", "vm-adm1", "vm-adm12"]
        );
        assert_eq!(group_chains("other", "o", &chains), Vec::<String>::new());
    }
}
