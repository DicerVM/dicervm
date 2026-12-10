use std::{path::PathBuf, sync::Arc, time::Instant};

/// Shared agent state.
#[derive(Clone)]
pub struct AppState {
    pub bg: Arc<crate::bg::Registry>,
    pub started: Instant,
    /// Where boot-time status (userdata result) is recorded.
    pub state_dir: PathBuf,
}

impl AppState {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            bg: Arc::default(),
            started: Instant::now(),
            state_dir,
        }
    }

    pub fn userdata_exit_file(&self) -> PathBuf {
        self.state_dir.join("userdata.exit")
    }
}
