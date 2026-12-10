//! `/proxy/v1/*`: brokered to the egress proxy's admin socket
//! (`<state-dir>/proxy/admin.sock`, served by `dicer proxy up`).

use super::Api;
use axum::{
    body::Body,
    extract::{Request, State},
    http::{HeaderName, StatusCode, header},
    response::{IntoResponse, Response},
};
use dicer_agent::error::ApiError;
use hyper_util::rt::TokioIo;
use std::path::PathBuf;

/// Where `dicer proxy up` listens for admin requests.
pub fn admin_socket(state_dir: &std::path::Path) -> PathBuf {
    state_dir.join("proxy").join("admin.sock")
}

fn not_running() -> Response {
    ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "proxy is not running").into_response()
}

pub async fn broker(State(api): State<Api>, req: Request) -> Response {
    let sock = admin_socket(&api.mgr.paths.state_dir);
    let stream = match tokio::net::UnixStream::connect(&sock).await {
        Ok(s) => s,
        Err(e) => {
            tracing::debug!("proxy admin socket {}: {e}", sock.display());
            return not_running();
        }
    };
    let (mut tx, conn) = match hyper::client::conn::http1::handshake(TokioIo::new(stream)).await {
        Ok(x) => x,
        Err(e) => {
            tracing::warn!("proxy admin socket {}: {e}", sock.display());
            return not_running();
        }
    };
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::debug!("proxy admin connection: {e}");
        }
    });

    let (mut parts, body) = req.into_parts();
    // The daemon has already checked the caller; its token stays here.
    parts.headers.remove(header::AUTHORIZATION);
    for h in [
        header::CONNECTION,
        HeaderName::from_static("keep-alive"),
        header::TE,
        header::UPGRADE,
    ] {
        parts.headers.remove(h);
    }
    parts
        .headers
        .insert(header::HOST, header::HeaderValue::from_static("localhost"));
    let path = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str().to_string())
        .unwrap_or_else(|| "/".into());
    parts.uri = match path.parse() {
        Ok(u) => u,
        Err(_) => return ApiError::bad_request("invalid path").into_response(),
    };
    let upstream = hyper::Request::from_parts(parts, body);
    match tx.send_request(upstream).await {
        Ok(res) => {
            let (parts, body) = res.into_parts();
            Response::from_parts(parts, Body::new(body))
        }
        Err(e) => {
            ApiError::new(StatusCode::BAD_GATEWAY, format!("proxy admin API: {e}")).into_response()
        }
    }
}
