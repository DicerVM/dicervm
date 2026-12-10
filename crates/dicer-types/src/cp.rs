//! Constants for `/vm/{h}/cp`.

pub const HEADER_FILE_MODE: &str = "x-slicer-file-mode";
pub const HEADER_UNPACKED_SIZE: &str = "x-slicer-unpacked-size";
pub const HEADER_SOURCE_TYPE: &str = "x-slicer-source-type";
pub const HEADER_SOURCE_NAME_B64: &str = "x-slicer-source-name-base64";

pub const SEMANTICS_V1: &str = "cp-v1";

/// Copy mode requested with `mode=`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CpMode {
    Binary,
    Tar,
    V1Binary,
    V1Tar,
    V1Recursive,
}

impl CpMode {
    pub fn parse(s: &str) -> Option<Self> {
        Some(match s {
            "" | "binary" => Self::Binary,
            "tar" => Self::Tar,
            "cp-v1-binary" => Self::V1Binary,
            "cp-v1-tar" => Self::V1Tar,
            "cp-v1-recursive" => Self::V1Recursive,
            _ => return None,
        })
    }

    pub fn is_v1(self) -> bool {
        matches!(self, Self::V1Binary | Self::V1Tar | Self::V1Recursive)
    }
}

/// Encode a source basename for `X-Slicer-Source-Name-Base64` (RawURL, no padding).
pub fn encode_source_name(name: &str) -> String {
    use base64::Engine;
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(name.as_bytes())
}
