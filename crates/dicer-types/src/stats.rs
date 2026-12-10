use crate::Time;
use serde::{Deserialize, Serialize};

/// `GET /nodes/stats` element.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NodeStat {
    pub hostname: String,
    pub ip: String,
    pub created_at: Time,
    pub snapshot: Option<Snapshot>,
    pub error: String,
}

/// Guest metrics snapshot. Field names are camelCase on the wire.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    pub hostname: String,
    pub arch: String,
    pub timestamp: Option<Time>,
    pub uptime: String,
    pub total_cpus: i64,
    pub total_memory: u64,
    pub memory_used: u64,
    pub memory_available: u64,
    pub memory_used_percent: f64,
    pub load_avg1: f64,
    pub load_avg5: f64,
    pub load_avg15: f64,
    pub disk_read_total: f64,
    pub disk_write_total: f64,
    pub network_read_total: f64,
    pub network_write_total: f64,
    #[serde(rename = "diskIOInflight")]
    pub disk_io_inflight: i64,
    pub open_connections: i64,
    pub open_files: i64,
    pub entropy: i64,
    pub disk_space_total: u64,
    pub disk_space_used: u64,
    pub disk_space_free: u64,
    pub disk_space_used_percent: f64,
}
