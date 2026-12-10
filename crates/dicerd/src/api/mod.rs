//! The SlicerVM-compatible REST API.

mod commits;
mod nodes;
mod proxy;
mod secrets;
mod vm;

use crate::manager::Manager;
use axum::{
    Json, Router,
    extract::{Request, State},
    http::{StatusCode, header},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    routing::{any, get, post},
};
use dicer_agent::error::ApiError;
use dicer_types::server::{Info, go_arch};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

#[derive(Clone)]
pub struct Api {
    pub mgr: Arc<Manager>,
    /// `None` = no auth (disabled, or a Unix socket listener).
    pub token: Option<Arc<String>>,
    pub shutdown: CancellationToken,
}

pub fn router(api: Api) -> Router {
    Router::new()
        .route("/info", get(info))
        .route("/healthz", get(healthz).head(healthz))
        .route("/metrics", get(metrics))
        .route("/daemon/shutdown", post(daemon_shutdown))
        .route("/hostgroup", get(nodes::host_groups))
        .route(
            "/hostgroup/{group}/nodes",
            get(nodes::list_group).post(nodes::create),
        )
        .route(
            "/hostgroup/{group}/nodes/{host}",
            axum::routing::delete(nodes::delete),
        )
        .route("/nodes", get(nodes::list_all))
        .route("/nodes/stats", get(nodes::all_stats))
        .route("/node/{host}/stats", get(nodes::one_stats))
        .route("/secrets", get(secrets::list).post(secrets::create))
        .route(
            "/secrets/{name}",
            axum::routing::patch(secrets::update).delete(secrets::delete),
        )
        .route("/vm/commits", get(commits::list))
        .route("/vm/commits/{id}", axum::routing::delete(commits::delete))
        .route("/vm/commits/{id}/fork", post(commits::fork))
        .route("/vm/{host}", get(vm::describe))
        .route("/vm/{host}/tags", get(vm::get_tags).patch(vm::patch_tags))
        .route("/vm/{host}/health", get(vm::health).head(vm::health_head))
        .route("/vm/{host}/logs", get(vm::logs))
        .route("/vm/{host}/shutdown", post(vm::shutdown))
        .route("/vm/{host}/pause", post(vm::pause))
        .route("/vm/{host}/resume", post(vm::resume))
        .route("/vm/{host}/suspend", post(vm::suspend))
        .route("/vm/{host}/restore", post(vm::restore))
        .route("/vm/{host}/relaunch", post(vm::relaunch))
        .route("/vm/{host}/commit", post(commits::commit))
        .route("/vm/{host}/shell", get(proxy::shell))
        .route("/vm/{host}/forward", get(proxy::forward))
        .route("/vm/{host}/{*rest}", any(proxy::agent))
        .route("/proxy/v1/{*rest}", any(not_implemented))
        .layer(middleware::from_fn_with_state(api.clone(), auth))
        .with_state(api)
}

async fn auth(State(api): State<Api>, req: Request, next: Next) -> Response {
    if let Some(token) = &api.token
        && req.uri().path() != "/healthz"
    {
        let ok = req
            .headers()
            .get(header::AUTHORIZATION)
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.strip_prefix("Bearer "))
            .is_some_and(|t| constant_time_eq(t.trim().as_bytes(), token.as_bytes()));
        if !ok {
            return ApiError::new(StatusCode::UNAUTHORIZED, "unauthorized").into_response();
        }
    }
    next.run(req).await
}

fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

async fn info() -> Json<Info> {
    Json(Info {
        version: env!("CARGO_PKG_VERSION").into(),
        git_commit: option_env!("DICER_GIT_COMMIT").unwrap_or_default().into(),
        platform: "linux".into(),
        arch: go_arch().into(),
    })
}

async fn healthz() -> &'static str {
    "OK"
}

async fn metrics(State(api): State<Api>) -> impl IntoResponse {
    let nodes = api.mgr.nodes(None, None, None).await;
    let mut out = String::from(
        "# HELP dicer_vms Number of VMs by host group and status.\n# TYPE dicer_vms gauge\n",
    );
    let mut counts = std::collections::BTreeMap::<(String, String), u64>::new();
    for n in &nodes {
        *counts
            .entry((
                n.host_group.clone(),
                format!("{:?}", n.status.unwrap_or_default()),
            ))
            .or_default() += 1;
    }
    for ((g, s), c) in counts {
        out.push_str(&format!(
            "dicer_vms{{hostgroup=\"{g}\",status=\"{s}\"}} {c}\n"
        ));
    }
    ([(header::CONTENT_TYPE, "text/plain; version=0.0.4")], out)
}

async fn daemon_shutdown(State(api): State<Api>) -> impl IntoResponse {
    api.shutdown.cancel();
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({"message": "shutting down"})),
    )
}

async fn not_implemented() -> ApiError {
    ApiError::new(
        StatusCode::NOT_IMPLEMENTED,
        "the egress proxy API is not implemented",
    )
}

/// Decode a query string into ordered pairs (repeated keys kept).
pub(crate) fn query_pairs(raw: &Option<String>) -> Vec<(String, String)> {
    form_urlencoded::parse(raw.as_deref().unwrap_or_default().as_bytes())
        .into_owned()
        .collect()
}

pub(crate) fn query_get(pairs: &[(String, String)], key: &str) -> Option<String> {
    pairs.iter().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

pub(crate) fn query_all(pairs: &[(String, String)], key: &str) -> Vec<String> {
    pairs
        .iter()
        .filter(|(k, _)| k == key)
        .map(|(_, v)| v.clone())
        .collect()
}

pub(crate) fn wait_timeout(pairs: &[(String, String)]) -> Result<std::time::Duration, ApiError> {
    match query_get(pairs, "timeout").filter(|t| !t.is_empty()) {
        Some(t) => {
            dicer_types::parse_go_duration(&t).map_err(|e| ApiError::bad_request(e.to_string()))
        }
        None => Ok(std::time::Duration::from_secs(300)),
    }
}
