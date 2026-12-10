//! Golden wire tests. The JSON comes from the SlicerVM Go SDK's own tests
//! (`client_test.go`), so these pin us to what real clients send and accept.

use dicer_types::{
    commit::{CommitResponse, ForkRequest, ForkResponse},
    node::{CreateNodeRequest, CreateNodeResponse, DeleteResponse, VmDescription, VmTagUpdate},
};

#[test]
fn tag_update_bodies() {
    let replace_empty: VmTagUpdate = serde_json::from_str(r#"{"replace":[]}"#).unwrap();
    assert_eq!(replace_empty.replace, Some(vec![]));
    let clear_name: VmTagUpdate = serde_json::from_str(r#"{"name":""}"#).unwrap();
    assert_eq!(clear_name.name.as_deref(), Some(""));
    let add: VmTagUpdate = serde_json::from_str(r#"{"add":["role=builder"]}"#).unwrap();
    assert_eq!(add.add, ["role=builder"]);
    assert!(add.replace.is_none() && add.name.is_none());
}

#[test]
fn fork_body_empty_lists_mean_clear() {
    let body = r#"{"network":{"allow":[]},"tags":["job=review"],"tag_mode":"replace","secrets":[],"persistent":false,"fixups":[],"vcpu":1,"ram_bytes":536870912}"#;
    let req: ForkRequest = serde_json::from_str(body).unwrap();
    assert_eq!(req.network.as_ref().unwrap().allow, Some(vec![]));
    assert_eq!(req.network.as_ref().unwrap().drop, None);
    assert_eq!(req.secrets, Some(vec![]));
    assert_eq!(req.fixups, Some(vec![]));
    assert_eq!(req.persistent, Some(false));
    // Round-trips byte-for-byte.
    assert_eq!(serde_json::to_string(&req).unwrap(), body);
}

#[test]
fn create_node_network_inherit_vs_clear() {
    let req: CreateNodeRequest = serde_json::from_str(r#"{"network":{"allow":[]}}"#).unwrap();
    let net = req.network.unwrap();
    assert_eq!(net.allow, Some(vec![]));
    assert_eq!(net.drop, None);
    let empty: CreateNodeRequest = serde_json::from_str("{}").unwrap();
    assert_eq!(serde_json::to_string(&empty).unwrap(), "{}");
}

#[test]
fn responses_decode_like_go() {
    let r: CreateNodeResponse = serde_json::from_str(
        r#"{"hostname":"vm-1","ip":"192.168.1.10/24","created_at":"2026-04-13T10:09:25Z","arch":"arm64"}"#,
    )
    .unwrap();
    assert_eq!(r.ip, "192.168.1.10/24");

    let d: DeleteResponse =
        serde_json::from_str(r#"{"message":"VM deleted successfully","disk_removed":"true"}"#)
            .unwrap();
    assert_eq!(d.disk_removed, "true");

    let c: CommitResponse = serde_json::from_str(
        r#"{"hostname":"demo-1","commit_id":"cmt-demo","status":"committed","parent_status":"stopped","mode":"disk"}"#,
    )
    .unwrap();
    assert_eq!(c.parent_status, "stopped");

    let f: ForkResponse = serde_json::from_str(
        r#"{"hostname":"demo-2","source_hostname":"demo-1","commit_id":"cmt-demo","status":"forked","child_status":"running","mode":"disk"}"#,
    )
    .unwrap();
    assert_eq!(f.child_status, "running");
}

#[test]
fn describe_network_shape() {
    let json = r#"{"hostname":"vm-1","ip":"","created_at":"2026-04-13T10:09:25Z","network":{"mode":"isolated","policy_source":"vm","host_group":{"allow":["10.0.0.0/8"],"drop":[]},"override":{"allow":[]},"effective":{"allow":[],"drop":[]}},"open_agent_connections":0}"#;
    let d: VmDescription = serde_json::from_str(json).unwrap();
    assert_eq!(d.network.source, "vm");
    assert_eq!(d.network.r#override.as_ref().unwrap().allow, Some(vec![]));
    let out = serde_json::to_value(&d).unwrap();
    assert_eq!(out["network"]["effective"]["drop"], serde_json::json!([]));
    assert!(out.get("bg_execs").is_none());
}
