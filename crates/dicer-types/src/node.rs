use crate::{Time, omit};
use serde::{Deserialize, Serialize};

/// `GET /hostgroup` element.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct HostGroup {
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub max_count: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub name: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub count: i64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub ram_bytes: i64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub cpus: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arch: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub gpu_count: i64,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum NodeStatus {
    #[default]
    Running,
    Paused,
    Stopped,
}

/// `GET /nodes` element (Go `SlicerNode`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct Node {
    pub hostname: String,
    #[serde(
        rename = "hostgroup",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub host_group: String,
    pub ip: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub ram_bytes: i64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub cpus: i64,
    pub created_at: Time,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_agent_call: Option<Time>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arch: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub status: Option<NodeStatus>,
    #[serde(default, skip_serializing_if = "omit::is_false")]
    pub persistent: bool,
    #[serde(default, skip_serializing_if = "omit::is_false")]
    pub fork_finalisation_pending: bool,
}

/// `GET|PATCH /vm/{h}/tags` response.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct VmTags {
    pub hostname: String,
    pub tags: Vec<String>,
}

/// `PATCH /vm/{h}/tags` body.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct VmTagUpdate {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub add: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub remove: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replace: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

/// Network policy on create. `None` lists mean "inherit", `Some(vec![])` means "clear".
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NetworkPolicyOverride {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub allow: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drop: Option<Vec<String>>,
}

/// `POST /hostgroup/{g}/nodes` body.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CreateNodeRequest {
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub ram_bytes: i64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub cpus: i64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub gpu_count: i64,
    #[serde(default, skip_serializing_if = "omit::is_false")]
    pub persistent: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub disk_image: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub import_user: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ssh_keys: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub userdata: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ip: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tags: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub secrets: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<NetworkPolicyOverride>,
    /// Accepted for compatibility with the openapi spec; not supported yet.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub pci_devices: Vec<String>,
}

/// Create/relaunch response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CreateNodeResponse {
    pub hostname: String,
    #[serde(
        rename = "hostgroup",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub host_group: String,
    pub ip: String,
    pub created_at: Time,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub arch: String,
    #[serde(default)]
    pub persistent: bool,
}

/// `DELETE /hostgroup/{g}/nodes/{h}` response.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct DeleteResponse {
    pub message: String,
    /// A string on the wire ("true"/"false"), for compatibility.
    pub disk_removed: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// Resolved allow/drop policy (always serialises both lists).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct NetworkPolicy {
    #[serde(default)]
    pub allow: Vec<String>,
    #[serde(default)]
    pub drop: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct VmNetworkDescription {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
    #[serde(
        rename = "policy_source",
        default,
        skip_serializing_if = "String::is_empty"
    )]
    pub source: String,
    pub host_group: NetworkPolicy,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub r#override: Option<NetworkPolicyOverride>,
    pub effective: NetworkPolicy,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BgExecSummary {
    pub exec_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub command: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub pid: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub state: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
}

/// `GET /vm/{h}`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct VmDescription {
    #[serde(flatten)]
    pub node: Node,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub storage: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub image: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub commit_id: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub parent_commit_id: String,
    pub network: VmNetworkDescription,
    #[serde(default)]
    pub open_agent_connections: i64,
    /// `None` = agent unreachable (omitted), `Some(vec![])` = no jobs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bg_execs: Option<Vec<BgExecSummary>>,
}

/// `GET /vm/{h}/health`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct AgentHealth {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub hostname: String,
    #[serde(
        default,
        with = "crate::duration_ns",
        skip_serializing_if = "crate::duration_ns::is_zero"
    )]
    pub agent_uptime: std::time::Duration,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub agent_version: String,
    #[serde(
        default,
        with = "crate::duration_ns",
        skip_serializing_if = "crate::duration_ns::is_zero"
    )]
    pub system_uptime: std::time::Duration,
    #[serde(default, skip_serializing_if = "omit::is_false")]
    pub userdata_ran: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub userdata_exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub ip: String,
}

/// `GET /vm/{h}/logs`.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct LogsResponse {
    pub hostname: String,
    pub lines: i64,
    pub content: String,
}

/// `POST /vm/{h}/shutdown` JSON body (TS SDK).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ShutdownRequest {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub action: String,
    #[serde(default, skip_serializing_if = "omit::is_false")]
    pub force: bool,
}
