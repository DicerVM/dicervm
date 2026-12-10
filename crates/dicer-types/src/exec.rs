use crate::{Time, omit};
use serde::{Deserialize, Serialize};

/// Frame types in the NDJSON exec stream.
pub mod frame_type {
    pub const STARTED: &str = "started";
    pub const STDOUT: &str = "stdout";
    pub const STDERR: &str = "stderr";
    pub const EXIT: &str = "exit";
    pub const GAP: &str = "gap";
}

/// One NDJSON line of an exec stream (Go `SlicerExecWriteResult`).
///
/// `exit_code` is always serialised. The Go client stops at the first frame with
/// `type == "exit"`, a non-empty `error`, or a non-zero `exit_code`, so it must be
/// zero on every frame but the last.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExecFrame {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp: Option<Time>,
    #[serde(rename = "type", default, skip_serializing_if = "String::is_empty")]
    pub kind: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub pid: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub encoding: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub data: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Time>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signal: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stderr: String,
    #[serde(default)]
    pub exit_code: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_u64")]
    pub id: u64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub dropped_bytes: i64,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub dropped_frames: i64,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub message: String,
}

impl ExecFrame {
    pub fn is_terminal(&self) -> bool {
        self.kind == frame_type::EXIT || !self.error.is_empty() || self.exit_code != 0
    }
}

/// `buffered=true` exec response (Go `ExecResult`).
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct ExecResult {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stdout: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub stderr: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub encoding: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub pid: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub started_at: Option<Time>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Time>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signal: String,
    #[serde(default)]
    pub exit_code: i32,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub error: String,
}

/// stdio encoding requested with `stdio=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stdio {
    #[default]
    Text,
    Base64,
}

/// Query string of `POST /vm/{h}/exec`. Parsed from repeated keys (`args`, `env`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ExecQuery {
    pub cmd: String,
    pub args: Vec<String>,
    pub env: Vec<String>,
    /// `None` = the guest's default non-root user.
    pub uid: Option<u32>,
    pub gid: Option<u32>,
    pub cwd: String,
    pub shell: String,
    pub stdio: Stdio,
    pub stdin: bool,
    pub buffered: bool,
    pub background: bool,
    pub ring_bytes: Option<u64>,
}

impl ExecQuery {
    /// Parse from decoded `(key, value)` query pairs.
    pub fn from_pairs<'a>(
        pairs: impl IntoIterator<Item = (&'a str, &'a str)>,
    ) -> Result<Self, String> {
        let mut q = ExecQuery::default();
        for (k, v) in pairs {
            match k {
                "cmd" | "command" => q.cmd = v.to_string(),
                "args" | "arg" => q.args.push(v.to_string()),
                "env" => q.env.push(v.to_string()),
                "uid" if !v.is_empty() => {
                    q.uid = Some(v.parse().map_err(|_| format!("invalid uid {v:?}"))?)
                }
                "gid" if !v.is_empty() => {
                    q.gid = Some(v.parse().map_err(|_| format!("invalid gid {v:?}"))?)
                }
                "cwd" => q.cwd = v.to_string(),
                "shell" => q.shell = v.to_string(),
                "stdio" => {
                    q.stdio = match v {
                        "" | "text" => Stdio::Text,
                        "base64" => Stdio::Base64,
                        _ => return Err(format!("invalid stdio {v:?}")),
                    }
                }
                "stdin" => q.stdin = parse_bool(v),
                "buffered" => q.buffered = parse_bool(v),
                "background" => q.background = parse_bool(v),
                "ring_bytes" if !v.is_empty() => {
                    q.ring_bytes = Some(v.parse().map_err(|_| format!("invalid ring_bytes {v:?}"))?)
                }
                _ => {}
            }
        }
        if q.cmd.is_empty() {
            return Err("cmd is required".into());
        }
        Ok(q)
    }
}

pub fn parse_bool(v: &str) -> bool {
    matches!(v, "1" | "t" | "T" | "true" | "TRUE" | "True")
}

/// Background exec launch response.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BgExecStarted {
    pub exec_id: String,
    pub pid: i64,
    pub started_at: Time,
    pub ring_bytes: i64,
}

/// Background exec info (Go `ExecBackgroundInfo`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct BgExecInfo {
    pub exec_id: String,
    pub pid: i64,
    pub command: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub args: Vec<String>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub cwd: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub uid: u32,
    pub started_at: Time,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Time>,
    pub bytes_written: i64,
    pub bytes_dropped: i64,
    pub next_id: u64,
    pub ring_bytes: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct KillRequest {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signal: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_i64")]
    pub grace_ms: i64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct KillResponse {
    pub exec_id: String,
    pub pid: i64,
    pub running: bool,
    pub signal_sent: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WaitExitResponse {
    pub exec_id: String,
    pub running: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub exit_code: Option<i32>,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub signal: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ended_at: Option<Time>,
    pub timed_out: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ReapResponse {
    pub exec_id: String,
    pub reaped: bool,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exit_code_always_present() {
        let f = ExecFrame {
            kind: "stdout".into(),
            data: "aGk=".into(),
            ..Default::default()
        };
        assert_eq!(
            serde_json::to_string(&f).unwrap(),
            r#"{"type":"stdout","data":"aGk=","exit_code":0}"#
        );
    }

    #[test]
    fn legacy_frame_parses() {
        let f: ExecFrame = serde_json::from_str(
            r#"{"timestamp":"2025-09-02T07:39:32.388239809Z","stdout":"Hello\n","stderr":"","exit_code":0}"#,
        )
        .unwrap();
        assert_eq!(f.stdout, "Hello\n");
        assert!(!f.is_terminal());
    }

    #[test]
    fn query_repeated_args() {
        let q = ExecQuery::from_pairs([
            ("cmd", "echo"),
            ("args", "a"),
            ("args", "b"),
            ("uid", "0"),
            ("stdio", "base64"),
        ])
        .unwrap();
        assert_eq!(q.args, ["a", "b"]);
        assert_eq!(q.uid, Some(0));
        assert_eq!(q.stdio, Stdio::Base64);
    }
}
