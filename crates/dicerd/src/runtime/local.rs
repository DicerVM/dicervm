//! The `local` runtime: each VM is an in-process guest agent listening on a
//! Unix socket. Commands run on the host as the daemon's user. No isolation;
//! for development and API compatibility tests only.

use super::{AgentIo, Instance, LaunchSpec, Runtime};
use crate::config::HostGroupConfig;
use async_trait::async_trait;
use dicer_net::NetworkSpec;
use std::{
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};
use tokio::sync::watch;

pub struct LocalRuntime {
    root: PathBuf,
}

impl LocalRuntime {
    pub fn new(root: PathBuf) -> Self {
        Self { root }
    }
}

struct LocalInstance {
    socket: PathBuf,
    server: Mutex<Option<tokio::task::JoinHandle<()>>>,
    exited: watch::Sender<bool>,
}

impl LocalInstance {
    fn stop(&self) {
        if let Some(h) = self.server.lock().unwrap().take() {
            h.abort();
        }
        let _ = std::fs::remove_file(&self.socket);
        self.exited.send_replace(true);
    }
}

#[async_trait]
impl Instance for LocalInstance {
    async fn connect_agent(&self) -> anyhow::Result<AgentIo> {
        Ok(Box::new(
            tokio::net::UnixStream::connect(&self.socket).await?,
        ))
    }
    async fn pause(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn resume(&self) -> anyhow::Result<()> {
        Ok(())
    }
    async fn snapshot(&self, _: &Path, _: &Path) -> anyhow::Result<()> {
        anyhow::bail!("the local runtime does not support memory snapshots")
    }
    async fn request_stop(&self) -> anyhow::Result<()> {
        self.stop();
        Ok(())
    }
    async fn wait_exit(&self) {
        let mut rx = self.exited.subscribe();
        let _ = rx.wait_for(|e| *e).await;
    }
    async fn kill(&self) {
        self.stop();
    }
}

#[async_trait]
impl Runtime for LocalRuntime {
    fn name(&self) -> &'static str {
        "local"
    }

    fn supports_snapshots(&self) -> bool {
        false
    }

    async fn init_group(
        &self,
        _: &HostGroupConfig,
        _: &NetworkSpec,
        _: &str,
    ) -> anyhow::Result<()> {
        Ok(())
    }

    async fn launch(&self, spec: LaunchSpec) -> anyhow::Result<Arc<dyn Instance>> {
        let dir = self.root.join(&spec.hostname);
        std::fs::create_dir_all(&dir)?;
        let socket = dir.join("agent.sock");
        let _ = std::fs::remove_file(&socket);
        let state = dicer_agent::AppState::new(dir.join("agent-state"));
        // Run userdata like the real agent would, so `wait=userdata` works.
        if let Some(boot) = spec.boot.boot_config(&spec.hostname).await {
            let exit_file = state.userdata_exit_file();
            let _ = std::fs::create_dir_all(&state.state_dir);
            let provider = spec.boot.clone();
            let host = spec.hostname.clone();
            tokio::spawn(async move {
                let code = if boot.userdata.trim().is_empty() {
                    0
                } else {
                    match tokio::process::Command::new("/bin/sh")
                        .arg("-c")
                        .arg(&boot.userdata)
                        .status()
                        .await
                    {
                        Ok(s) => s.code().unwrap_or(1),
                        Err(_) => 127,
                    }
                };
                let _ = std::fs::write(exit_file, code.to_string());
                provider.userdata_done(&host, code).await;
            });
        }
        let listener = tokio::net::UnixListener::bind(&socket)?;
        let app = dicer_agent::router(state);
        let server = tokio::spawn(async move {
            let _ = axum::serve(listener, app).await;
        });
        Ok(Arc::new(LocalInstance {
            socket,
            server: Mutex::new(Some(server)),
            exited: watch::Sender::new(false),
        }))
    }

    async fn release_network(&self, _: &str, _: Option<&NetworkSpec>) -> anyhow::Result<()> {
        Ok(())
    }

    async fn remove_disk(&self, hostname: &str) -> anyhow::Result<()> {
        let _ = std::fs::remove_dir_all(self.root.join(hostname));
        Ok(())
    }

    async fn commit_disk(&self, _: &str, _: &str) -> anyhow::Result<()> {
        Ok(())
    }

    async fn remove_commit(&self, _: &str) -> anyhow::Result<()> {
        Ok(())
    }
}
