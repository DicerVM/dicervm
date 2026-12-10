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
/// Guest directory secrets are written to (SlicerVM uses /run/slicer/secrets).
pub const SECRETS_DIR: &str = "/run/dicer/secrets";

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
    /// CA certificates (one PEM `CERTIFICATE` block each) to add to the guest
    /// trust store, from the host group's `ca:` config.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub ca_certs: Vec<String>,
}

/// Splits PEM text into its `CERTIFICATE` blocks, each returned as a
/// normalised PEM string ending in a newline. Other blocks (keys, CRLs) and
/// text between blocks are skipped.
pub fn split_pem_certs(text: &str) -> Vec<String> {
    const BEGIN: &str = "-----BEGIN CERTIFICATE-----";
    const END: &str = "-----END CERTIFICATE-----";
    let mut out = Vec::new();
    let mut cur: Option<String> = None;
    for line in text.lines().map(str::trim) {
        match &mut cur {
            None if line == BEGIN => cur = Some(format!("{BEGIN}\n")),
            None => {}
            Some(block) if line == END => {
                block.push_str(END);
                block.push('\n');
                out.push(std::mem::take(block));
                cur = None;
            }
            // Malformed: a header inside a block. Drop the block.
            Some(_) if line.starts_with("-----") => {
                cur = (line == BEGIN).then(|| format!("{BEGIN}\n"));
            }
            Some(block) if !line.is_empty() => {
                block.push_str(line);
                block.push('\n');
            }
            Some(_) => {}
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_certificate_blocks() {
        let text = "junk\n-----BEGIN CERTIFICATE-----\r\nAAAA\r\nBB==\r\n-----END CERTIFICATE-----\n\
            -----BEGIN PRIVATE KEY-----\nKKKK\n-----END PRIVATE KEY-----\n\
              -----BEGIN CERTIFICATE-----\n  CCCC\n-----END CERTIFICATE-----";
        assert_eq!(
            split_pem_certs(text),
            vec![
                "-----BEGIN CERTIFICATE-----\nAAAA\nBB==\n-----END CERTIFICATE-----\n",
                "-----BEGIN CERTIFICATE-----\nCCCC\n-----END CERTIFICATE-----\n",
            ]
        );
        assert!(split_pem_certs("-----BEGIN CERTIFICATE-----\nAAAA\n").is_empty());
    }

    #[test]
    fn ca_certs_default_empty() {
        let c: BootConfig = serde_json::from_str(r#"{"hostname":"a"}"#).unwrap();
        assert!(c.ca_certs.is_empty());
        assert!(!serde_json::to_string(&c).unwrap().contains("ca_certs"));
    }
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
