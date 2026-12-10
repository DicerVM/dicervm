use crate::{Time, omit};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Secret {
    pub name: String,
    pub size: i64,
    pub permissions: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub uid: u32,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub gid: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub modified_at: Option<Time>,
}

/// `POST /secrets`. `data` is base64.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CreateSecretRequest {
    pub name: String,
    pub data: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub permissions: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub uid: u32,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub gid: u32,
}

/// `PATCH /secrets/{name}`. `data` is base64.
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct UpdateSecretRequest {
    pub data: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub permissions: String,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub uid: u32,
    #[serde(default, skip_serializing_if = "omit::is_zero_u32")]
    pub gid: u32,
}
