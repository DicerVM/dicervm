//! Agent-facing endpoints, proxied to the guest agent's `/v1/...` API.

use super::Api;
use crate::agent;
use axum::{
    body::Body,
    extract::{OriginalUri, Path, State, ws::WebSocketUpgrade},
    http::{HeaderMap, Method, StatusCode},
    response::{IntoResponse, Response},
};
use dicer_agent::error::ApiError;

/// Paths under `/vm/{h}/` that are passed through to the agent.
fn allowed(rest: &str) -> bool {
    rest == "exec"
        || rest.starts_with("exec/")
        || rest == "cp"
        || rest.starts_with("fs/")
        || rest == "secrets/sync"
}

pub async fn agent(
    State(api): State<Api>,
    Path((host, rest)): Path<(String, String)>,
    method: Method,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    body: Body,
) -> Result<Response, ApiError> {
    if !allowed(&rest) {
        api.mgr.record(&host)?;
        return Err(ApiError::not_found(format!(
            "no route for /vm/{host}/{rest}"
        )));
    }
    let (_vm, inst, guard) = api.mgr.agent_instance(&host).await?;
    let resp = agent::proxy(
        inst.as_ref(),
        method,
        &format!("/v1/{rest}"),
        uri.query(),
        &headers,
        body,
    )
    .await
    .map_err(|e| ApiError::new(StatusCode::BAD_GATEWAY, format!("{e:#}")))?;
    // Keep the connection counted until the (possibly streaming) body ends.
    let (parts, body) = resp.into_parts();
    let body = Body::from_stream(futures::StreamExt::map(body.into_data_stream(), move |c| {
        let _keep = &guard;
        c
    }));
    Ok(Response::from_parts(parts, body))
}

async fn ws_proxy(
    api: Api,
    host: String,
    agent_path: String,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let (_vm, inst, guard) = api.mgr.agent_instance(&host).await?;
    match agent::connect_ws(inst.as_ref(), &agent_path, &headers).await {
        Ok(upstream) => Ok(ws.on_upgrade(move |client| async move {
            let _guard = guard;
            agent::pipe_ws(client, upstream).await;
        })),
        Err(Ok(agent_resp)) => Ok(agent_resp.into_response()),
        Err(Err(e)) => Err(ApiError::new(StatusCode::BAD_GATEWAY, format!("{e:#}"))),
    }
}

pub async fn shell(
    State(api): State<Api>,
    Path(host): Path<String>,
    OriginalUri(uri): OriginalUri,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    let path = match uri.query() {
        Some(q) => format!("/v1/shell?{q}"),
        None => "/v1/shell".into(),
    };
    ws_proxy(api, host, path, headers, ws).await
}

pub async fn forward(
    State(api): State<Api>,
    Path(host): Path<String>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    ws_proxy(api, host, "/v1/forward".into(), headers, ws).await
}
