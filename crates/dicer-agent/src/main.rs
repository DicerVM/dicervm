use clap::{Parser, Subcommand};
use dicer_agent::{AppState, boot, router, upload};
use std::{net::SocketAddr, path::PathBuf, sync::Arc};

#[derive(Parser)]
#[command(name = "dicer-agent", version, about = "DicerVM guest agent")]
struct Cli {
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Serve the agent API.
    Serve {
        /// vsock port to listen on.
        #[arg(long, default_value_t = 1024)]
        vsock_port: u32,
        /// Listen on TCP instead of vsock (development and tests).
        #[arg(long)]
        tcp: Option<SocketAddr>,
        /// Directory for agent state (userdata result, etc).
        #[arg(long, default_value = "/var/lib/dicer-agent")]
        state_dir: PathBuf,
        /// Skip boot-time guest setup (hostname, DNS, keys, secrets, userdata).
        #[arg(long)]
        no_boot: bool,
        /// Fetch boot config over TCP from this address instead of host vsock.
        /// Without it, boot setup is skipped when `--tcp` is used.
        #[arg(long, value_name = "HOST:PORT")]
        boot_addr: Option<SocketAddr>,
    },
    /// Chunked copy helper used by the SlicerVM Go SDK.
    Upload {
        #[command(subcommand)]
        cmd: UploadCmd,
    },
}

#[derive(Subcommand)]
enum UploadCmd {
    Check,
    Finalise {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        uid: Option<u32>,
        #[arg(long)]
        gid: Option<u32>,
    },
    Abort {
        #[arg(long)]
        manifest: PathBuf,
        #[arg(long)]
        uid: Option<u32>,
        #[arg(long)]
        gid: Option<u32>,
    },
}

fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    match cli.cmd {
        Cmd::Upload { cmd } => match cmd {
            UploadCmd::Check => {
                upload::check();
                Ok(())
            }
            UploadCmd::Finalise { manifest, uid, gid } => upload::finalise(&manifest, uid, gid),
            UploadCmd::Abort { manifest, .. } => upload::abort(&manifest),
        },
        Cmd::Serve {
            vsock_port,
            tcp,
            state_dir,
            no_boot,
            boot_addr,
        } => {
            tracing_subscriber::fmt()
                .with_env_filter(
                    tracing_subscriber::EnvFilter::try_from_default_env()
                        .unwrap_or_else(|_| "info".into()),
                )
                .init();
            tokio::runtime::Runtime::new()?.block_on(serve(
                vsock_port,
                tcp,
                state_dir,
                boot_target(no_boot, tcp, boot_addr),
            ))
        }
    }
}

fn boot_target(
    no_boot: bool,
    tcp: Option<SocketAddr>,
    boot_addr: Option<SocketAddr>,
) -> Option<boot::BootTarget> {
    if no_boot {
        tracing::info!("boot setup disabled (--no-boot)");
        return None;
    }
    match (boot_addr, tcp) {
        (Some(addr), _) => Some(boot::BootTarget::Tcp(addr)),
        (None, Some(_)) => {
            tracing::info!("boot setup skipped in --tcp mode (pass --boot-addr to enable)");
            None
        }
        (None, None) => Some(boot::BootTarget::default()),
    }
}

async fn serve(
    vsock_port: u32,
    tcp: Option<SocketAddr>,
    state_dir: PathBuf,
    boot_target: Option<boot::BootTarget>,
) -> anyhow::Result<()> {
    let _ = std::fs::create_dir_all(&state_dir);
    let mut state = AppState::new(state_dir);
    if let Some(target) = boot_target {
        let b = Arc::new(boot::Boot::new(target, boot::BootPaths::default()));
        state = state.with_boot(b.clone());
        // Synchronously, so health never reports a stale result.
        boot::clear_userdata_result(&state);
        tokio::spawn(boot::run(b, state.clone()));
    }
    let app = router(state);
    if let Some(addr) = tcp {
        let listener = tokio::net::TcpListener::bind(addr).await?;
        tracing::info!("listening on tcp {addr}");
        axum::serve(listener, app).await?;
    } else {
        let listener = tokio_vsock::VsockListener::bind(tokio_vsock::VsockAddr::new(
            tokio_vsock::VMADDR_CID_ANY,
            vsock_port,
        ))?;
        tracing::info!("listening on vsock port {vsock_port}");
        axum::serve(VsockListener(listener), app).await?;
    }
    Ok(())
}

/// Adapter so `axum::serve` can accept vsock connections.
struct VsockListener(tokio_vsock::VsockListener);

impl axum::serve::Listener for VsockListener {
    type Io = tokio_vsock::VsockStream;
    type Addr = tokio_vsock::VsockAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.0.accept().await {
                Ok(conn) => return conn,
                Err(e) => {
                    tracing::warn!("vsock accept: {e}");
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await;
                }
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.0.local_addr()
    }
}
