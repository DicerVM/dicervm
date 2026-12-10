use crate::{error::ApiError, state::AppState};
use axum::{Json, extract::State, http::StatusCode};
use dicer_types::node::AgentHealth;
use std::time::Duration;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

/// `GET /v1/health`. 503 while boot-time guest setup is still running, so
/// callers waiting for the agent don't run commands before the hostname,
/// DNS, trusted CAs and secrets are in place.
pub async fn health(State(state): State<AppState>) -> Result<Json<AgentHealth>, ApiError> {
    if !state.setup_done() {
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "guest setup in progress",
        ));
    }
    let userdata = std::fs::read_to_string(state.userdata_exit_file()).ok();
    let userdata_exit_code = userdata
        .as_deref()
        .and_then(|s| s.trim().parse::<i32>().ok());
    Ok(Json(AgentHealth {
        hostname: nix::unistd::gethostname()
            .map(|h| h.to_string_lossy().into_owned())
            .unwrap_or_default(),
        // Never report zero: clients treat a positive uptime as "ready".
        agent_uptime: state.started.elapsed().max(Duration::from_nanos(1)),
        agent_version: VERSION.to_string(),
        system_uptime: system_uptime(),
        userdata_ran: userdata.is_some(),
        userdata_exit_code,
        ip: primary_ipv4().unwrap_or_default(),
    }))
}

fn system_uptime() -> Duration {
    std::fs::read_to_string("/proc/uptime")
        .ok()
        .and_then(|s| s.split_whitespace().next()?.parse::<f64>().ok())
        .map(Duration::from_secs_f64)
        .unwrap_or_default()
}

/// The first non-loopback IPv4 address.
pub fn primary_ipv4() -> Option<String> {
    nix::ifaddrs::getifaddrs().ok()?.find_map(|ifa| {
        let addr = ifa.address?.as_sockaddr_in()?.ip();
        (!addr.is_loopback()).then(|| addr.to_string())
    })
}
