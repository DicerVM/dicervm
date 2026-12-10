//! The admin API, `/proxy/v1/*`, served by the daemon.

use crate::Proxy;
use crate::rules::Rule;
use crate::state::{ClientInfo, NewRule, NewSecret, SecretInfo, Store, StoreError};
use axum::{
    Json, Router,
    body::Bytes,
    extract::{Path, Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
    routing::{any, delete, get, post},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize, Serializer, de::DeserializeOwned};
use std::sync::Arc;

/// Go's zero `time.Time`, which the SDKs treat as "not set".
const ZERO_TIME: &str = "0001-01-01T00:00:00Z";

fn go_time<S: Serializer>(t: &Option<DateTime<Utc>>, s: S) -> Result<S::Ok, S::Error> {
    match t {
        Some(t) => t.serialize(s),
        None => s.serialize_str(ZERO_TIME),
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ClientCreated {
    pub name: String,
    pub token: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Serialize)]
struct SecretOut {
    name: String,
    host: String,
    #[serde(rename = "type")]
    kind: String,
    created_at: DateTime<Utc>,
    #[serde(serialize_with = "go_time")]
    updated_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "go_time")]
    adopted_at: Option<DateTime<Utc>>,
    #[serde(serialize_with = "go_time")]
    refreshed_at: Option<DateTime<Utc>>,
}

impl From<SecretInfo> for SecretOut {
    fn from(s: SecretInfo) -> Self {
        Self {
            name: s.name,
            host: s.host,
            kind: s.kind,
            created_at: s.created_at,
            updated_at: s.updated_at,
            adopted_at: s.adopted_at,
            refreshed_at: s.refreshed_at,
        }
    }
}

/// A rule as the SDKs expect it: `expires` is always present.
#[derive(Serialize)]
struct RuleOut {
    host: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    methods: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    paths: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    ports: Vec<u16>,
    #[serde(serialize_with = "go_time")]
    expires: Option<DateTime<Utc>>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    passthrough: bool,
}

impl From<Rule> for RuleOut {
    fn from(r: Rule) -> Self {
        Self {
            host: r.host,
            secret: r.secret,
            methods: r.methods,
            paths: r.paths,
            ports: r.ports,
            expires: r.expires,
            passthrough: r.passthrough,
        }
    }
}

#[derive(Deserialize)]
struct CreateClientReq {
    #[serde(default)]
    name: String,
    #[serde(default)]
    token: Option<String>,
}

#[derive(Deserialize)]
struct CreateSecretReq {
    #[serde(default)]
    name: String,
    #[serde(default)]
    host: String,
    #[serde(default, rename = "type")]
    kind: Option<String>,
    #[serde(default)]
    value: String,
    #[serde(default)]
    source_file: Option<String>,
    #[serde(default)]
    force: bool,
}

#[derive(Deserialize)]
struct AllowReq {
    #[serde(default)]
    client: String,
    #[serde(default)]
    host: String,
    #[serde(default)]
    secret: Option<String>,
    #[serde(default)]
    methods: Option<Vec<String>>,
    #[serde(default)]
    paths: Option<Vec<String>>,
    #[serde(default)]
    ports: Option<Vec<i64>>,
    #[serde(default)]
    ttl_seconds: Option<i64>,
    #[serde(default)]
    passthrough: bool,
}

impl From<AllowReq> for NewRule {
    fn from(a: AllowReq) -> Self {
        Self {
            client: a.client,
            host: a.host,
            secret: a.secret,
            methods: a.methods.unwrap_or_default(),
            paths: a.paths.unwrap_or_default(),
            ports: a.ports.unwrap_or_default(),
            ttl_seconds: a.ttl_seconds.unwrap_or(0),
            passthrough: a.passthrough,
        }
    }
}

struct ApiError(StatusCode, String);

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(serde_json::json!({ "error": self.1 }))).into_response()
    }
}

impl From<StoreError> for ApiError {
    fn from(e: StoreError) -> Self {
        let code = match &e {
            StoreError::NotFound(_) => StatusCode::NOT_FOUND,
            StoreError::Conflict(_) => StatusCode::CONFLICT,
            StoreError::BadRequest(_) => StatusCode::BAD_REQUEST,
            StoreError::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let msg = match &e {
            StoreError::Internal(e) => format!("{e:#}"),
            e => e.to_string(),
        };
        Self(code, msg)
    }
}

fn parse<T: DeserializeOwned>(b: &Bytes) -> Result<T, ApiError> {
    serde_json::from_slice(b)
        .map_err(|e| ApiError(StatusCode::BAD_REQUEST, format!("invalid JSON body: {e}")))
}

fn required(field: &str, v: &str) -> Result<(), ApiError> {
    if v.trim().is_empty() {
        return Err(ApiError(
            StatusCode::BAD_REQUEST,
            format!("{field} is required"),
        ));
    }
    Ok(())
}

type St = State<Arc<Store>>;

/// `GET /proxy/v1/info` (DicerVM extension): where a host group's proxy
/// listens, so clients can configure guests.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct ProxyInfo {
    /// The listen address (may be unspecified, 0.0.0.0).
    pub bind: String,
    pub http_port: u16,
    pub https_port: u16,
    pub hostgroup: String,
    pub mode: String,
}

#[derive(Deserialize)]
struct InfoQuery {
    #[serde(default)]
    hostgroup: Option<String>,
}

/// `?hostgroup=G` picks a host group's listeners. Without it the only
/// one is returned, or 400 when there are several.
async fn info(State(p): State<Proxy>, Query(q): Query<InfoQuery>) -> Result<Response, ApiError> {
    let all = p.listeners();
    match q.hostgroup.as_deref().filter(|g| !g.is_empty()) {
        Some(g) => match all.iter().find(|l| l.hostgroup == g) {
            Some(l) => Ok(Json(l.clone()).into_response()),
            None => Err(ApiError(
                StatusCode::NOT_FOUND,
                format!("host group {g} has no proxy"),
            )),
        },
        None => match all.as_slice() {
            [] => Err(ApiError(
                StatusCode::SERVICE_UNAVAILABLE,
                "proxy is not running".into(),
            )),
            [one] => Ok(Json(one.clone()).into_response()),
            _ => {
                let names: Vec<&str> = all.iter().map(|l| l.hostgroup.as_str()).collect();
                Err(ApiError(
                    StatusCode::BAD_REQUEST,
                    format!(
                        "several host groups have a proxy ({}); pass ?hostgroup=",
                        names.join(", ")
                    ),
                ))
            }
        },
    }
}

/// The admin routes. Other paths under `/proxy/v1/` get 404.
pub fn router(proxy: Proxy) -> Router {
    Router::new()
        .route("/proxy/v1/info", get(info))
        .route("/proxy/v1/clients", get(list_clients).post(create_client))
        .route(
            "/proxy/v1/clients/{name}",
            get(client_rules).delete(delete_client),
        )
        .route("/proxy/v1/secrets", get(list_secrets).post(create_secret))
        .route("/proxy/v1/secrets/{name}", delete(delete_secret))
        .route("/proxy/v1/allows", post(add_allow))
        .route("/proxy/v1/allows/revoke", post(revoke_tuple))
        .route("/proxy/v1/allows/{client}/{host}", delete(revoke_host))
        .route(
            "/proxy/v1/{*rest}",
            any(|| async { ApiError(StatusCode::NOT_FOUND, "not found".into()) }),
        )
        .with_state(proxy)
}

async fn list_clients(State(s): St) -> Json<Vec<ClientInfo>> {
    Json(s.list_clients())
}

async fn create_client(State(s): St, body: Bytes) -> Result<Response, ApiError> {
    let r: CreateClientReq = parse(&body)?;
    required("name", &r.name)?;
    let (info, token) = s.create_client(r.name.trim(), r.token)?;
    tracing::info!("admin: created client {}", info.name);
    Ok((
        StatusCode::CREATED,
        Json(ClientCreated {
            name: info.name,
            token,
            created_at: info.created_at,
        }),
    )
        .into_response())
}

async fn client_rules(State(s): St, Path(name): Path<String>) -> Result<Response, ApiError> {
    let rules: Vec<RuleOut> = s.client_rules(&name)?.into_iter().map(Into::into).collect();
    Ok(Json(rules).into_response())
}

async fn delete_client(State(s): St, Path(name): Path<String>) -> Result<StatusCode, ApiError> {
    s.delete_client(&name)?;
    tracing::info!("admin: deleted client {name}");
    Ok(StatusCode::NO_CONTENT)
}

async fn list_secrets(State(s): St) -> Json<Vec<SecretOut>> {
    Json(s.list_secrets().into_iter().map(Into::into).collect())
}

async fn create_secret(State(s): St, body: Bytes) -> Result<Response, ApiError> {
    let r: CreateSecretReq = parse(&body)?;
    required("name", &r.name)?;
    required("host", &r.host)?;
    let info = s.create_secret(NewSecret {
        name: r.name.trim().to_string(),
        host: r.host,
        kind: r.kind.unwrap_or_default(),
        value: r.value,
        source_file: r.source_file,
        force: r.force,
    })?;
    tracing::info!(
        "admin: stored secret {} ({}) for {}",
        info.name,
        info.kind,
        info.host
    );
    Ok((StatusCode::CREATED, Json(SecretOut::from(info))).into_response())
}

async fn delete_secret(State(s): St, Path(name): Path<String>) -> Result<StatusCode, ApiError> {
    s.delete_secret(&name)?;
    tracing::info!("admin: deleted secret {name}");
    Ok(StatusCode::NO_CONTENT)
}

async fn add_allow(State(s): St, body: Bytes) -> Result<Response, ApiError> {
    let r: AllowReq = parse(&body)?;
    required("client", &r.client)?;
    required("host", &r.host)?;
    let client = r.client.clone();
    let rule = s.add_rule(r.into())?;
    tracing::info!("admin: allowed {client} to reach {}", rule.host);
    Ok((StatusCode::CREATED, Json(RuleOut::from(rule))).into_response())
}

async fn revoke_tuple(State(s): St, body: Bytes) -> Result<StatusCode, ApiError> {
    let r: AllowReq = parse(&body)?;
    required("client", &r.client)?;
    required("host", &r.host)?;
    let (client, host) = (r.client.clone(), r.host.clone());
    s.revoke_tuple(r.into())?;
    tracing::info!("admin: revoked one rule of {client} for {host}");
    Ok(StatusCode::NO_CONTENT)
}

async fn revoke_host(
    State(s): St,
    Path((client, host)): Path<(String, String)>,
) -> Result<StatusCode, ApiError> {
    s.revoke_host(&client, &host)?;
    tracing::info!("admin: revoked every rule of {client} for {host}");
    Ok(StatusCode::NO_CONTENT)
}
