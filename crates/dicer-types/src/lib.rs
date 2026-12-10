//! SlicerVM-compatible wire types.
//!
//! Every struct here mirrors a struct from the MIT-licensed SlicerVM Go SDK
//! (`github.com/slicervm/sdk`) field-for-field, including Go's `omitempty`
//! behaviour, so that unmodified SDK clients can talk to DicerVM.
//! See `docs/api-contract.md` for the full contract.

pub mod boot;
pub mod commit;
pub mod cp;
pub mod duration;
pub mod error;
pub mod exec;
pub mod ext4;
pub mod finalise;
pub mod fs;
pub mod node;
pub mod secret;
pub mod server;
pub mod shell;
pub mod stats;

pub use duration::parse_go_duration;
pub use error::ErrorBody;

/// Timestamp type used on the wire (RFC 3339).
pub type Time = chrono::DateTime<chrono::Utc>;

/// Helpers that emulate Go's `omitempty` for `skip_serializing_if`.
pub(crate) mod omit {
    pub fn is_zero_i64(v: &i64) -> bool {
        *v == 0
    }
    pub fn is_zero_u64(v: &u64) -> bool {
        *v == 0
    }
    pub fn is_zero_u32(v: &u32) -> bool {
        *v == 0
    }
    pub fn is_false(v: &bool) -> bool {
        !*v
    }
}

/// `time.Duration` on the wire: integer nanoseconds.
pub mod duration_ns {
    use serde::{Deserialize, Deserializer, Serializer};
    use std::time::Duration;

    pub fn serialize<S: Serializer>(d: &Duration, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_i64(d.as_nanos().min(i64::MAX as u128) as i64)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Duration, D::Error> {
        let ns = i64::deserialize(d)?;
        Ok(Duration::from_nanos(ns.max(0) as u64))
    }

    pub fn is_zero(d: &Duration) -> bool {
        d.is_zero()
    }
}
