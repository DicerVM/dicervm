//! Boot-time configuration the guest agent fetches from the daemon.
//!
//! At boot the agent connects to the host over vsock (CID 2, port
//! [`BOOT_PORT`]) and speaks HTTP/1.1:
//!
//! - `GET /v1/boot` → [`BootConfig`]
//! - `GET /v1/secrets` → `Vec<SecretFile>` (current values; re-fetched on
//!   `POST /v1/secrets/sync` to the agent)
//! - `POST /v1/userdata` with [`UserdataResult`] once userdata has run.

use serde::{Deserialize, Serialize};

/// vsock port the daemon listens on for guest-initiated connections.
pub const BOOT_PORT: u32 = 1025;
/// vsock port the guest agent listens on.
pub const AGENT_PORT: u32 = 1024;
/// Guest directory secrets are written to (SlicerVM-compatible path).
pub const SECRETS_DIR: &str = "/run/slicer/secrets";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct BootConfig {
    pub hostname: String,
    /// VM address with prefix (`192.168.137.2/24`); empty when offline.
    pub ip: String,
    pub gateway: String,
    pub dns_servers: Vec<String>,
    /// Shell script run once (as root) on first boot.
    pub userdata: String,
    /// Authorized keys installed for the default user.
    pub ssh_keys: Vec<String>,
    /// Forked VM: regenerate machine-id / SSH host keys before userdata.
    pub fixups: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct SecretFile {
    pub name: String,
    /// base64
    pub data: String,
    pub permissions: String,
    pub uid: u32,
    pub gid: u32,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UserdataResult {
    pub exit_code: i32,
}
