//! Finalising a memory fork (hot fork).
//!
//! A VM restored from another VM's memory snapshot still carries the source's
//! identity in RAM: hostname, IP address, MAC, machine-id, SSH host keys, RNG
//! state and a wall clock frozen at capture time. The daemon sends
//! `POST /v1/finalise` with a [`FinaliseRequest`] to the child's agent, which
//! applies the child's identity before the child leaves network quarantine.

use crate::boot::{BootConfig, SecretFile};
use serde::{Deserialize, Serialize};

/// Agent path of the finalisation endpoint.
pub const FINALISE_PATH: &str = "/v1/finalise";

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FinaliseRequest {
    /// The child's boot configuration (hostname, address, DNS, SSH keys,
    /// fixups). `userdata` is used only to mark it as already run.
    pub boot: BootConfig,
    /// Guest MAC for `eth0` (`aa:bb:cc:dd:ee:ff`); empty leaves it alone.
    pub mac: String,
    /// Host wall clock, nanoseconds since the Unix epoch; 0 leaves the clock alone.
    pub unix_nanos: i64,
    /// Random bytes (base64) mixed into the guest's entropy pool.
    pub entropy: String,
    /// The child's secrets; files not listed are removed.
    pub secrets: Vec<SecretFile>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct FinaliseResponse {
    pub hostname: String,
    /// Steps applied, in order.
    pub steps: Vec<String>,
}
