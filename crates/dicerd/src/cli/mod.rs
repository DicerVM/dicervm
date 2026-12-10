//! The `dicer` command-line client. It mirrors the SlicerVM `slicer` command
//! tree and talks to the daemon over its REST API.

mod agent;
mod ca;
pub mod client;
mod commit;
mod cp;
mod disk;
mod exec;
mod forward;
mod image;
mod new;
mod output;
mod proxy;
mod route;
mod secret;
mod service;
mod shell;
pub mod up;
mod vm;
pub mod wt;

use clap::{Args, Subcommand};
use client::{Client, ConnArgs};

#[derive(Subcommand)]
pub enum Command {
    /// Show the client and daemon versions.
    Info(JsonFlag),
    /// Show the client version, and the daemon version when it is reachable.
    Version,
    /// Manage VMs.
    #[command(subcommand, visible_alias = "v")]
    Vm(VmCmd),
    /// List VMs (shortcut for `vm list`).
    Ls(vm::ListArgs),
    /// Copy files to or from a VM (shortcut for `vm cp`).
    Cp(cp::CpArgs),
    /// Open an interactive shell in a VM (shortcut for `vm shell`).
    Shell(shell::ShellArgs),
    /// Background commands (shortcut for `vm bg`).
    #[command(subcommand)]
    Bg(exec::BgCmd),
    /// Start a stopped persistent VM again (shortcut for `vm relaunch`).
    Relaunch(vm::RelaunchArgs),
    /// Wait until a VM is ready (shortcut for `vm ready`).
    Ready(vm::ReadyArgs),
    /// Manage secrets shared with VMs.
    #[command(subcommand, visible_alias = "secrets")]
    Secret(secret::SecretCmd),
    /// Manage host-group CAs (runs on the daemon host, as root).
    #[command(subcommand)]
    Ca(ca::CaCmd),

    /// Launch a VM with a clean shell: copy a directory in, or reattach.
    #[command(visible_alias = "ws")]
    Workspace(agent::WorkspaceCmd),
    /// Push a git worktree into a VM and pull its commits back.
    #[command(subcommand, visible_alias = "wt")]
    Worktree(wt::WtCmd),
    /// Egress proxy: run it, and manage its clients, secrets and rules.
    #[command(subcommand)]
    Proxy(proxy::ProxyCmd),
    /// Run Claude Code in a VM: provision one, copy a directory in, or reattach.
    Claude(agent::AgentArgs),
    /// Run Codex in a VM: provision one, copy a directory in, or reattach.
    Codex(agent::AgentArgs),
    /// Run OpenCode in a VM: provision one, copy a directory in, or reattach.
    Opencode(agent::AgentArgs),
    /// Run Amp in a VM: provision one, copy a directory in, or reattach.
    Amp(agent::AgentArgs),
    /// Run GitHub Copilot CLI in a VM: provision one, copy a directory in, or reattach.
    Copilot(agent::AgentArgs),
    /// Run Pi in a VM: provision one, copy a directory in, or reattach.
    Pi(agent::AgentArgs),
    /// Print a daemon config for a new host group.
    New(new::NewArgs),
    /// Run the daemon as a systemd service.
    #[command(subcommand)]
    Service(service::ServiceCmd),
    /// Manage the images VMs are made from (talks to containerd; needs root).
    #[command(subcommand, visible_alias = "images")]
    Image(image::ImageCmd),
    /// Inspect and export VM root disks (talks to containerd; needs root).
    #[command(subcommand, visible_alias = "disks")]
    Disk(disk::DiskCmd),
    /// Not implemented yet.
    Update(Rest),
    /// Not implemented yet.
    Activate(Rest),
}

/// Swallows any arguments of a command that is not implemented.
#[derive(Args)]
pub struct Rest {
    #[arg(
        trailing_var_arg = true,
        allow_hyphen_values = true,
        hide = true,
        num_args = 0..
    )]
    args: Vec<String>,
}

#[derive(Args)]
pub struct JsonFlag {
    /// Print JSON.
    #[arg(long)]
    json: bool,
}

#[derive(Subcommand)]
pub enum VmCmd {
    /// List VMs.
    #[command(visible_aliases = ["ls", "l"])]
    List(vm::ListArgs),
    /// List host groups.
    #[command(visible_alias = "groups")]
    Group(JsonFlag),
    /// Show a VM's details.
    Describe(vm::HostJson),
    /// Show the guest agent's health (does not block).
    Health(vm::HostJson),
    /// Show a VM's serial console log.
    Logs(vm::LogsArgs),
    /// Show resource usage of VMs.
    Top(vm::TopArgs),
    /// Create a VM in a host group.
    #[command(visible_alias = "launch")]
    Add(vm::AddArgs),
    /// Delete a VM and its disk.
    #[command(visible_aliases = ["rm", "remove"])]
    Delete(vm::DeleteArgs),
    /// Shut down or reboot a VM.
    Shutdown(vm::ShutdownArgs),
    /// Pause a VM.
    Pause(vm::HostArg),
    /// Resume a paused VM.
    Resume(vm::HostArg),
    /// Snapshot a persistent VM to disk and stop it.
    Suspend(vm::HostArg),
    /// Restore a suspended VM.
    Restore(vm::RestoreArgs),
    /// Start a stopped persistent VM again.
    Relaunch(vm::RelaunchArgs),
    /// Wait until a VM's agent (or userdata) is ready.
    Ready(vm::ReadyArgs),
    /// Inspect and change a VM's tags.
    #[command(subcommand)]
    Tag(vm::TagCmd),
    /// Run a command in a VM.
    Exec(exec::ExecArgs),
    /// Copy files to or from a VM.
    Cp(cp::CpArgs),
    /// Open an interactive shell in a VM.
    Shell(shell::ShellArgs),
    /// Forward local ports or sockets to a VM.
    Forward(forward::ForwardArgs),
    /// Background commands that outlive the client.
    #[command(subcommand)]
    Bg(exec::BgCmd),
    /// Commit a stopped persistent VM's disk, or list and delete commits.
    Commit(commit::CommitArgs),
    /// Start a new VM from a commit.
    Fork(commit::ForkArgs),
    /// Print `ip route` commands for reaching VMs from another machine.
    Route(route::RouteArgs),
}

/// Run a client command and return the process exit code.
/// Long-running commands that set up their own (timestamped) logging.
pub fn is_service(cmd: &Command) -> bool {
    matches!(cmd, Command::Proxy(proxy::ProxyCmd::Up(_)))
}

pub fn run(conn: ConnArgs, cmd: Command) -> i32 {
    // Exit quietly when stdout is a closed pipe (`dicer ls | head`).
    // SAFETY: restoring the default disposition installs no handler.
    unsafe {
        let _ = nix::sys::signal::signal(
            nix::sys::signal::Signal::SIGPIPE,
            nix::sys::signal::SigHandler::SigDfl,
        );
    }
    let rt = match tokio::runtime::Runtime::new() {
        Ok(rt) => rt,
        Err(e) => {
            tracing::error!("{e}");
            return 1;
        }
    };
    let res = rt.block_on(dispatch(conn, cmd));
    // Do not wait for blocking stdin readers.
    rt.shutdown_background();
    match res {
        Ok(code) => code,
        Err(e) => {
            tracing::error!("{e:#}");
            1
        }
    }
}

fn not_implemented(name: &str) -> anyhow::Result<i32> {
    anyhow::bail!("`dicer {name}` is not implemented yet")
}

async fn dispatch(mut conn: ConnArgs, cmd: Command) -> anyhow::Result<i32> {
    // Commands that need no daemon.
    match &cmd {
        Command::Vm(VmCmd::Route(a)) => return route::run(a),
        Command::Ca(a) => return ca::run(a),
        Command::Workspace(agent::WorkspaceCmd { sub: Some(s), .. }) => {
            return not_implemented(&format!("workspace {}", s.name()));
        }
        Command::Update(_) => return not_implemented("update"),
        Command::Activate(_) => return not_implemented("activate"),
        _ => {}
    }
    let cmd = match cmd {
        Command::New(a) => return new::run(&a),
        Command::Service(a) => return service::run(&a),
        Command::Image(a) => return image::run(a).await,
        Command::Disk(a) => return disk::run(&conn, a).await,
        Command::Proxy(proxy::ProxyCmd::Up(a)) => return proxy::up(a).await,
        Command::Proxy(proxy::ProxyCmd::Oauth(a)) => return proxy::oauth(a).await,
        // `--token` here is the new client's token, not the API token.
        Command::Proxy(proxy::ProxyCmd::Client(proxy::ClientCmd::Create { name, .. })) => {
            Command::Proxy(proxy::ProxyCmd::Client(proxy::ClientCmd::Create {
                name,
                token: conn.token.take(),
            }))
        }
        cmd => cmd,
    };
    let c = Client::from_args(&conn)?;
    match cmd {
        Command::Info(a) => vm::info(&c, a.json).await,
        Command::Version => vm::version(&c).await,
        Command::Ls(a) => vm::list(&c, &a).await,
        Command::Cp(a) => cp::run(&c, &a).await,
        Command::Shell(a) => shell::run(&c, &a).await,
        Command::Bg(a) => exec::bg(&c, a).await,
        Command::Relaunch(a) => vm::relaunch(&c, &a).await,
        Command::Ready(a) => vm::ready(&c, &a).await,
        Command::Secret(a) => secret::run(&c, a).await,
        Command::Proxy(a) => proxy::run(&c, a).await,
        Command::Workspace(w) => agent::run(&c, &agent::WORKSPACE, &w.launch).await,
        Command::Claude(a) => agent::run(&c, &agent::CLAUDE, &a).await,
        Command::Codex(a) => agent::run(&c, &agent::CODEX, &a).await,
        Command::Opencode(a) => agent::run(&c, &agent::OPENCODE, &a).await,
        Command::Amp(a) => agent::run(&c, &agent::AMP, &a).await,
        Command::Copilot(a) => agent::run(&c, &agent::COPILOT, &a).await,
        Command::Pi(a) => agent::run(&c, &agent::PI, &a).await,
        Command::Worktree(a) => wt::run(&c, a).await,
        Command::Vm(v) => match v {
            VmCmd::List(a) => vm::list(&c, &a).await,
            VmCmd::Group(a) => vm::groups(&c, a.json).await,
            VmCmd::Describe(a) => vm::describe(&c, &a).await,
            VmCmd::Health(a) => vm::health(&c, &a).await,
            VmCmd::Logs(a) => vm::logs(&c, &a).await,
            VmCmd::Top(a) => vm::top(&c, &a).await,
            VmCmd::Add(a) => vm::add(&c, &a).await,
            VmCmd::Delete(a) => vm::delete(&c, &a).await,
            VmCmd::Shutdown(a) => vm::shutdown(&c, &a).await,
            VmCmd::Pause(a) => vm::power(&c, &a.host, "pause").await,
            VmCmd::Resume(a) => vm::power(&c, &a.host, "resume").await,
            VmCmd::Suspend(a) => vm::power(&c, &a.host, "suspend").await,
            VmCmd::Restore(a) => vm::restore(&c, &a).await,
            VmCmd::Relaunch(a) => vm::relaunch(&c, &a).await,
            VmCmd::Ready(a) => vm::ready(&c, &a).await,
            VmCmd::Tag(a) => vm::tag(&c, a).await,
            VmCmd::Exec(a) => exec::exec(&c, &a).await,
            VmCmd::Cp(a) => cp::run(&c, &a).await,
            VmCmd::Shell(a) => shell::run(&c, &a).await,
            VmCmd::Forward(a) => forward::run(&c, &a).await,
            VmCmd::Bg(a) => exec::bg(&c, a).await,
            VmCmd::Commit(a) => commit::commit(&c, a).await,
            VmCmd::Fork(a) => commit::fork(&c, &a).await,
            VmCmd::Route(_) => unreachable!(),
        },
        _ => unreachable!(),
    }
}
