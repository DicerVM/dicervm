//! `/proxy/v1/*`: the egress proxy's admin API. The daemon serves it when
//! a host group has `proxy:`; otherwise every route answers 503.

use axum::{
    http::StatusCode,
    response::{IntoResponse, Response},
};
use dicer_agent::error::ApiError;

pub async fn not_configured() -> Response {
    ApiError::new(
        StatusCode::SERVICE_UNAVAILABLE,
        "proxy is not running: no host group has a proxy block",
    )
    .into_response()
}
