use crate::{Time, omit};
use serde::{Deserialize, Serialize};

/// `fs/stat` and `fs/readdir` entry. `mtime` is an RFC 3339 string.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FsInfo {
    pub name: String,
    /// "file" | "directory" | "symlink"
    #[serde(rename = "type")]
    pub kind: String,
    pub size: i64,
    pub mtime: Time,
    /// Octal permission string, e.g. "0644".
    pub mode: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct MkdirRequest {
    pub path: String,
    #[serde(default, skip_serializing_if = "omit::is_false")]
    pub recursive: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub mode: String,
}

/// One `fs/watch` SSE event payload.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct WatchEvent {
    pub id: u64,
    #[serde(rename = "type")]
    pub kind: String,
    pub path: String,
    pub timestamp: Time,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub size: i64,
    #[serde(rename = "isDir", default, skip_serializing_if = "omit::is_false")]
    pub is_dir: bool,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}
