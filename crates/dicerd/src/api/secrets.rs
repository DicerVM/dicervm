use super::Api;
use crate::store::{SecretRecord, write_atomic};
use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
    response::IntoResponse,
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use chrono::Utc;
use dicer_agent::error::ApiError;
use dicer_types::secret::{CreateSecretRequest, Secret};

fn valid_name(n: &str) -> bool {
    !n.is_empty()
        && n.len() <= 253
        && n != "."
        && n != ".."
        && n.chars()
            .all(|c| c.is_ascii_alphanumeric() || "._-".contains(c))
}

fn perms(p: &str) -> Result<String, ApiError> {
    if p.is_empty() {
        return Ok("0600".into());
    }
    let v = u32::from_str_radix(p, 8)
        .map_err(|_| ApiError::bad_request(format!("invalid permissions {p:?}")))?;
    Ok(format!("{:04o}", v & 0o7777))
}

fn to_api(r: &SecretRecord) -> Secret {
    Secret {
        name: r.name.clone(),
        size: r.size,
        permissions: r.permissions.clone(),
        uid: r.uid,
        gid: r.gid,
        modified_at: Some(r.modified_at),
    }
}

pub async fn list(State(api): State<Api>) -> Json<Vec<Secret>> {
    Json(
        api.mgr
            .store
            .read(|s| s.secrets.values().map(to_api).collect()),
    )
}

pub async fn create(
    State(api): State<Api>,
    Json(req): Json<CreateSecretRequest>,
) -> Result<impl IntoResponse, ApiError> {
    if !valid_name(&req.name) {
        return Err(ApiError::bad_request(format!(
            "invalid secret name {:?}",
            req.name
        )));
    }
    if api.mgr.store.read(|s| s.secrets.contains_key(&req.name)) {
        return Err(ApiError::conflict(format!(
            "secret {} already exists",
            req.name
        )));
    }
    let data = B64
        .decode(req.data.trim())
        .map_err(|_| ApiError::bad_request("data must be base64"))?;
    write_atomic(&api.mgr.secret_file(&req.name), &data, 0o600)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let rec = SecretRecord {
        name: req.name.clone(),
        size: data.len() as i64,
        permissions: perms(&req.permissions)?,
        uid: req.uid,
        gid: req.gid,
        modified_at: Utc::now(),
    };
    api.mgr
        .store
        .update(|s| s.secrets.insert(rec.name.clone(), rec.clone()))
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok((StatusCode::CREATED, Json(to_api(&rec))))
}

/// `PATCH /secrets/{name}` body. Omitted fields keep their current values (the
/// Go SDK always sends `data`; other clients may update only metadata).
#[derive(serde::Deserialize)]
pub struct SecretPatch {
    #[serde(default)]
    data: Option<String>,
    #[serde(default)]
    permissions: Option<String>,
    #[serde(default)]
    uid: Option<u32>,
    #[serde(default)]
    gid: Option<u32>,
}

pub async fn update(
    State(api): State<Api>,
    Path(name): Path<String>,
    Json(req): Json<SecretPatch>,
) -> Result<Json<Secret>, ApiError> {
    let mut rec = api
        .mgr
        .store
        .read(|s| s.secrets.get(&name).cloned())
        .ok_or_else(|| ApiError::not_found(format!("secret {name} not found")))?;
    if let Some(data) = &req.data {
        let data = B64
            .decode(data.trim())
            .map_err(|_| ApiError::bad_request("data must be base64"))?;
        write_atomic(&api.mgr.secret_file(&name), &data, 0o600)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        rec.size = data.len() as i64;
    }
    if let Some(p) = req.permissions.as_deref().filter(|p| !p.is_empty()) {
        rec.permissions = perms(p)?;
    }
    if let Some(uid) = req.uid {
        rec.uid = uid;
    }
    if let Some(gid) = req.gid {
        rec.gid = gid;
    }
    rec.modified_at = Utc::now();
    api.mgr
        .store
        .update(|s| s.secrets.insert(name.clone(), rec.clone()))
        .map_err(|e| ApiError::internal(e.to_string()))?;
    api.mgr.sync_secret(&name).await;
    Ok(Json(to_api(&rec)))
}

pub async fn delete(
    State(api): State<Api>,
    Path(name): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let existed = api
        .mgr
        .store
        .update(|s| s.secrets.remove(&name).is_some())
        .map_err(|e| ApiError::internal(e.to_string()))?;
    if !existed {
        return Err(ApiError::not_found(format!("secret {name} not found")));
    }
    let _ = std::fs::remove_file(api.mgr.secret_file(&name));
    api.mgr.sync_secret(&name).await;
    Ok(Json(serde_json::json!({"name": name, "deleted": true})))
}
