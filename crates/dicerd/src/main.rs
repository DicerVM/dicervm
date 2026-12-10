use anyhow::Context;
use clap::{Parser, Subcommand, ValueEnum};
use dicerd::{
    api::{self, Api},
    config::{Config, Paths},
    manager::Manager,
    runtime::{Runtime, firecracker::FirecrackerRuntime, local::LocalRuntime},
    store::{Store, write_atomic},
};
use std::{path::PathBuf, sync::Arc};
use tokio_util::sync::CancellationToken;

mod cli;

#[derive(Parser)]
#[command(
    name = "dicer",
    version,
    about = "DicerVM: Firecracker microVMs with a SlicerVM-compatible API"
)]
struct Cli {
    /// Connection settings for client commands (ignored by `up`).
    #[command(flatten)]
    conn: cli::client::ConnArgs,
    /// Log filter, e.g. `debug` or `warn,dicerd=debug` (default: `RUST_LOG`,
    /// else `info`).
    #[arg(long, global = true, env = "DICER_LOG")]
    log_level: Option<String>,
    #[command(subcommand)]
    cmd: Cmd,
}

/// Logs to stderr. Client commands omit timestamps and module paths.
fn init_logging(level: Option<&str>, client: bool) {
    use std::io::IsTerminal;
    let filter = match level {
        Some(l) => tracing_subscriber::EnvFilter::new(l),
        None => tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| {
            // Library crates stay quiet in client commands unless asked.
            if client {
                "warn,dicer=info,dicerd=info"
            } else {
                "info"
            }
            .into()
        }),
    };
    let b = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .with_ansi(std::io::stderr().is_terminal());
    if client {
        b.without_time().with_target(false).init();
    } else {
        b.init();
    }
}

#[derive(Clone, Copy, ValueEnum)]
enum RuntimeKind {
    /// Firecracker microVMs (needs root, KVM, containerd with devmapper).
    Firecracker,
    /// In-process guest agents on the host; no isolation. For development and tests.
    Local,
}

/// The variants differ a lot in size; the enum is parsed once.
#[allow(clippy::large_enum_variant)]
#[derive(Subcommand)]
enum Cmd {
    /// Run the daemon.
    Up {
        /// Config file (SlicerVM's slicer.yaml format).
        #[arg(default_value = "dicer.yaml")]
        config: PathBuf,
        #[arg(long, value_enum, default_value = "firecracker")]
        runtime: RuntimeKind,
        #[arg(long, default_value = "/var/lib/dicer")]
        state_dir: PathBuf,
        #[arg(long, default_value = "/run/dicer")]
        run_dir: PathBuf,
        #[arg(long, default_value = "/var/log/dicer")]
        log_dir: PathBuf,
        #[arg(long, env = "DICER_FIRECRACKER", default_value = "firecracker")]
        firecracker: PathBuf,
        #[arg(
            long,
            env = "DICER_CONTAINERD",
            default_value = "/run/containerd/containerd.sock"
        )]
        containerd: PathBuf,
        /// Before starting, kill VMMs left in the run directory and remove the
        /// host groups' bridges, TAPs and nftables chains left by an unclean exit.
        #[arg(long)]
        force: bool,
        /// Suspend running persistent VMs to disk when the daemon stops, and
        /// restore them on the next start (sets the config's
        /// `suspend_on_shutdown`; host groups can still opt out).
        #[arg(long)]
        suspend_on_shutdown: bool,
    },
    #[command(flatten)]
    Client(cli::Command),
}

fn main() -> anyhow::Result<()> {
    let args = Cli::parse();
    let cmd = match args.cmd {
        Cmd::Client(cmd) => {
            init_logging(args.log_level.as_deref(), true);
            let code = cli::run(args.conn, cmd);
            use std::io::Write;
            let _ = std::io::stdout().flush();
            std::process::exit(code);
        }
        up => up,
    };
    init_logging(args.log_level.as_deref(), false);
    let Cmd::Up {
        config,
        runtime,
        state_dir,
        run_dir,
        log_dir,
        firecracker,
        containerd,
        force,
        suspend_on_shutdown,
    } = cmd
    else {
        unreachable!()
    };
    tokio::runtime::Runtime::new()?.block_on(async move {
        let mut cfg = Config::load(&config)?;
        cfg.suspend_on_shutdown |= suspend_on_shutdown;
        let paths = Paths {
            state_dir,
            run_dir,
            log_dir,
        };
        for d in [&paths.state_dir, &paths.run_dir, &paths.log_dir] {
            std::fs::create_dir_all(d).with_context(|| format!("create {}", d.display()))?;
        }
        let firecracker = which(&firecracker);
        if force {
            match runtime {
                RuntimeKind::Firecracker => cli::up::force_cleanup(&cfg, &paths).await?,
                RuntimeKind::Local => {
                    tracing::info!("--force has nothing to clean up for --runtime local")
                }
            }
        }
        let rt: Arc<dyn Runtime> = match runtime {
            RuntimeKind::Firecracker => Arc::new(
                FirecrackerRuntime::new(cfg.clone(), paths.clone(), firecracker, containerd)
                    .await?,
            ),
            RuntimeKind::Local => Arc::new(LocalRuntime::new(paths.run_dir.join("local"))),
        };
        let store = Store::open(&paths.state_file())?;
        let token = load_token(&paths)?;
        let mgr = Manager::new(cfg.clone(), paths.clone(), store, rt);
        if let Err(e) = mgr.start().await {
            mgr.stop_proxy().await;
            return Err(e);
        }

        let shutdown = CancellationToken::new();
        let unix = !cfg.api.socket.is_empty() || cfg.api.bind_address.starts_with('/');
        let auth = cfg.api.auth.enabled && !unix;
        let app = api::router(Api {
            mgr: mgr.clone(),
            token: auth.then(|| Arc::new(token)),
            shutdown: shutdown.clone(),
        });
        let stop = {
            let s = shutdown.clone();
            async move {
                tokio::select! {
                    _ = s.cancelled() => {},
                    _ = tokio::signal::ctrl_c() => {},
                    _ = sigterm() => {},
                }
            }
        };
        if unix {
            let path = if cfg.api.socket.is_empty() {
                &cfg.api.bind_address
            } else {
                &cfg.api.socket
            };
            let _ = std::fs::remove_file(path);
            let listener =
                tokio::net::UnixListener::bind(path).with_context(|| format!("bind {path}"))?;
            tracing::info!("API listening on unix:{path}");
            axum::serve(listener, app)
                .with_graceful_shutdown(stop)
                .await?;
        } else {
            let addr = format!("{}:{}", cfg.api.bind_address, cfg.api.port);
            let listener = tokio::net::TcpListener::bind(&addr)
                .await
                .with_context(|| format!("bind {addr}"))?;
            tracing::info!("API listening on http://{addr}");
            axum::serve(listener, app)
                .with_graceful_shutdown(stop)
                .await?;
        }
        tracing::info!("shutting down VMs");
        mgr.shutdown_all().await;
        mgr.release_host_network().await;
        mgr.stop_proxy().await;
        Ok(())
    })
}

async fn sigterm() {
    if let Ok(mut s) = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
        s.recv().await;
    }
}

/// Read the API token, creating a random one on first start.
fn load_token(paths: &Paths) -> anyhow::Result<String> {
    let path = paths.token_file();
    if let Ok(t) = std::fs::read_to_string(&path)
        && !t.trim().is_empty()
    {
        return Ok(t.trim().to_string());
    }
    use rand::Rng;
    let bytes: [u8; 32] = rand::rng().random();
    let token: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    write_atomic(&path, format!("{token}\n").as_bytes(), 0o640)?;
    tracing::info!("wrote new API token to {}", path.display());
    Ok(token)
}

/// Resolve a bare binary name against PATH.
fn which(p: &std::path::Path) -> PathBuf {
    if p.components().count() > 1 {
        return p.to_path_buf();
    }
    std::env::var_os("PATH")
        .and_then(|path| {
            std::env::split_paths(&path)
                .map(|d| d.join(p))
                .find(|c| c.is_file())
        })
        .unwrap_or_else(|| p.to_path_buf())
}
