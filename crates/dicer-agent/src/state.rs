use std::{
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Instant,
};

/// Shared agent state.
#[derive(Clone)]
pub struct AppState {
    pub bg: Arc<crate::bg::Registry>,
    pub started: Instant,
    /// Where boot-time status (userdata result) is recorded.
    pub state_dir: PathBuf,
    /// Channel to the daemon's boot endpoint (absent in dev mode).
    pub boot: Option<Arc<crate::boot::Boot>>,
    /// False while boot-time guest setup (hostname, DNS, CAs, secrets) is
    /// still running; `/v1/health` reports 503 until then.
    setup_done: Arc<AtomicBool>,
}

impl AppState {
    pub fn new(state_dir: PathBuf) -> Self {
        Self {
            bg: Arc::default(),
            started: Instant::now(),
            state_dir,
            boot: None,
            setup_done: Arc::new(AtomicBool::new(true)),
        }
    }

    pub fn with_boot(mut self, boot: Arc<crate::boot::Boot>) -> Self {
        self.boot = Some(boot);
        self.setup_done.store(false, Ordering::SeqCst);
        self
    }

    pub fn setup_done(&self) -> bool {
        self.setup_done.load(Ordering::SeqCst)
    }

    pub fn mark_setup_done(&self) {
        self.setup_done.store(true, Ordering::SeqCst);
    }

    pub fn userdata_exit_file(&self) -> PathBuf {
        self.state_dir.join("userdata.exit")
    }
}
