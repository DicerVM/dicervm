//! DicerVM guest agent.
//!
//! An HTTP server, normally on vsock, exposing the guest half of the SlicerVM
//! API under `/v1`. The daemon proxies `/vm/{hostname}/<x>` to `/v1/<x>`.

pub mod bg;
pub mod boot;
pub mod ca;
pub mod cp;
pub mod error;
pub mod exec;
pub mod finalise;
pub mod forward;
pub mod fs;
pub mod health;
pub mod process;
pub mod proxy;
pub mod rootfs;
pub mod shell;
pub mod state;
pub mod stats;
pub mod tarfix;
pub mod upload;
pub mod user;

use axum::{
    Router,
    routing::{get, post},
};
pub use state::AppState;

/// Logs to stderr, filtered by `RUST_LOG` (default `info`).
pub fn init_tracing() {
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .try_init();
}

pub fn router(state: AppState) -> Router {
    Router::new()
        .route("/v1/health", get(health::health).head(health::health))
        .route("/v1/stats", get(stats::stats))
        .route("/v1/exec", post(exec::exec).get(bg::list))
        .route("/v1/exec/{id}", get(bg::info).delete(bg::reap))
        .route("/v1/exec/{id}/logs", get(bg::logs))
        .route("/v1/exec/{id}/kill", post(bg::kill))
        .route("/v1/exec/{id}/wait-exit", get(bg::wait_exit))
        .route("/v1/cp", get(cp::download).post(cp::upload))
        .route("/v1/fs/readdir", get(fs::readdir))
        .route("/v1/fs/stat", get(fs::stat))
        .route("/v1/fs/mkdir", post(fs::mkdir))
        .route("/v1/fs/remove", axum::routing::delete(fs::remove))
        .route("/v1/fs/watch", get(fs::watch))
        .route("/v1/shell", get(shell::shell))
        .route("/v1/secrets/sync", post(boot::sync_handler))
        .route("/v1/finalise", post(finalise::finalise))
        .route("/v1/forward", get(forward::forward))
        .with_state(state)
}
