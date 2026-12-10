use std::{path::PathBuf, sync::Arc, time::Instant};

/// Shared agent state.
#[derive(Clone)]
pub struct AppState {
    pub bg: Arc<crate::bg::Registry>,
    pub started: Instant,
    /// Where boot-time status (userdata result) is recorded.
    pub state_dir: PathBuf,
    /// Channel to the daemon's boot endpoint (absent in dev mode).
    pub boot: Option<Arc<crate::boot::Boot>>,
}

impl AppState {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            bg: Arc::default(),
            started: Instant::now(),
            state_dir,
            boot: None,
        }
    }

    pub fn with_boot(mut self, boot: Arc<crate::boot::Boot>) -> Self {
        self.boot = Some(boot);
        self
    }

    pub fn userdata_exit_file(&self) -> PathBuf {
        self.state_dir.join("userdata.exit")
    }
}
