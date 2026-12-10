//! Agent launchers: `dicer amp|claude|codex|copilot|opencode|pi|workspace
//! [PATH|VM]`. Each creates a VM, installs the agent and attaches to it.
//!
//! Agents with an egress-proxy secret type (Claude Code, Codex, OpenCode,
//! Copilot) keep their credentials on the host: the proxy injects them and
//! the guest only gets placeholder files. `--copy-credentials` copies the
//! real files instead, as SlicerVM does.

mod creds;
mod egress;
mod guest;
mod placeholder;
mod session;
mod spec;

use super::{
    Rest,
    client::{Client, seg},
    cp::{self, CpArgs},
    vm, wt,
};
use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use dicer_proxy::admin::ProxyInfo;
use dicer_types::{
    node::{CreateNodeRequest, CreateNodeResponse, DeleteResponse, VmDescription},
    parse_go_duration,
};
use session::{Target, Tmux};
use spec::Spec;
use std::{
    net::IpAddr,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

pub use spec::{AMP, CLAUDE, CODEX, COPILOT, OPENCODE, PI, WORKSPACE};

#[derive(Args, Clone)]
pub struct AgentArgs {
    /// A directory to copy into a new VM, or an existing VM (hostname or
    /// name) to reattach to. Without it a VM is provisioned and left
    /// running.
    pub target: Option<String>,
    /// Host group for the new VM (needed when there are several).
    #[arg(long, short = 'g')]
    pub hostgroup: Option<String>,
    /// User for copies and sessions in the VM (default: the guest's
    /// non-root user).
    #[arg(long)]
    pub uid: Option<u32>,
    /// How long to wait for the VM's agent (Go duration).
    #[arg(long, default_value = "5m")]
    pub timeout: String,
    /// Session mode.
    #[arg(long, value_enum, default_value_t = Tmux::None)]
    pub tmux: Tmux,
    /// Friendly name for the new VM (the `name=` tag).
    #[arg(long, short = 'n')]
    pub name: Option<String>,
    /// Extra tag key=value for the new VM (repeatable).
    #[arg(long = "tag", short = 't')]
    pub tags: Vec<String>,
    /// Push the git worktree at PATH (default .) into the VM instead of
    /// copying a directory.
    #[arg(long, visible_alias = "wt", value_name = "PATH", num_args = 0..=1, default_missing_value = ".")]
    pub worktree: Option<PathBuf>,
    /// Delete the VM when the session ends (and make it non-persistent).
    #[arg(long)]
    pub rm: bool,
    /// Copy the agent's credential and config files from your home into
    /// the VM instead of using the egress proxy.
    #[arg(long)]
    pub copy_credentials: bool,
    /// Log in again (the dedicated login under ~/.config/dicer/logins).
    #[arg(long, conflicts_with_all = ["credentials", "adopt_host_credentials"])]
    pub login: bool,
    /// Hand this credentials file to the egress proxy instead of the
    /// dedicated login.
    #[arg(long, value_name = "FILE", conflicts_with = "adopt_host_credentials")]
    pub credentials: Option<PathBuf>,
    /// Hand the agent's own login on this host to the egress proxy. The
    /// proxy then rotates its refresh token, which logs the agent on this
    /// host out.
    #[arg(long)]
    pub adopt_host_credentials: bool,
    /// Run this shell command in the workspace instead of the agent
    /// (testing).
    #[arg(long, hide = true, env = "DICER_AGENT_CMD")]
    pub agent_cmd: Option<String>,
    /// Do not install the agent, tmux or the proxy helper (testing).
    #[arg(long, hide = true, env = "DICER_AGENT_NO_INSTALL")]
    pub no_install: bool,
}

/// `dicer workspace`: the clean-shell launcher. Subcommands are reserved
/// for declarative workspaces.
#[derive(Args)]
#[command(args_conflicts_with_subcommands = true)]
pub struct WorkspaceCmd {
    #[command(subcommand)]
    pub sub: Option<WorkspaceSub>,
    #[command(flatten)]
    pub launch: AgentArgs,
}

#[derive(Subcommand)]
pub enum WorkspaceSub {
    /// Not implemented yet.
    #[command(hide = true)]
    Up(Rest),
    /// Not implemented yet.
    #[command(hide = true)]
    Down(Rest),
    /// Not implemented yet.
    #[command(hide = true)]
    Push(Rest),
    /// Not implemented yet.
    #[command(hide = true)]
    Pull(Rest),
    /// Not implemented yet.
    #[command(hide = true)]
    Status(Rest),
}

impl WorkspaceSub {
    pub fn name(&self) -> &'static str {
        match self {
            Self::Up(_) => "up",
            Self::Down(_) => "down",
            Self::Push(_) => "push",
            Self::Pull(_) => "pull",
            Self::Status(_) => "status",
        }
    }
}

/// `--worktree`: push the git worktree at `path` into the VM with
/// `dicer wt`, which also tags the VM so `dicer wt pull` finds it.
async fn push_worktree(c: &Client, host: &str, path: &Path) -> anyhow::Result<wt::PushResult> {
    let opts = wt::PushOpts {
        path: path.to_path_buf(),
        depth: None,
        force: false,
    };
    wt::push_into(c, host, &opts).await
}

enum Mode {
    Provision,
    Copy(PathBuf),
    Worktree(PathBuf),
    Reattach(String),
}

fn mode(a: &AgentArgs) -> anyhow::Result<Mode> {
    if let Some(p) = &a.worktree {
        if a.target.is_some() {
            bail!("pass either a path or VM, or --worktree, not both");
        }
        return Ok(Mode::Worktree(p.clone()));
    }
    Ok(match &a.target {
        None => Mode::Provision,
        Some(t) if Path::new(t).is_dir() => Mode::Copy(PathBuf::from(t)),
        Some(t) => Mode::Reattach(t.clone()),
    })
}

fn tags(spec: &Spec, a: &AgentArgs) -> Vec<String> {
    let mut t = vec![];
    if let Some(n) = &a.name {
        t.push(format!("name={n}"));
    }
    if spec.command.is_some() {
        t.push("agent".into());
    }
    t.push(spec.name.into());
    t.extend(a.tags.iter().cloned());
    t
}

/// Where the session script lives in the guest.
fn script_path(home: &str, spec: &Spec) -> String {
    format!("{home}/.dicer/{}.sh", spec.name)
}

/// What the launch set up in the guest.
struct Prepared {
    dir: String,
    script: String,
}

/// The egress proxy for this launch.
struct Egress<'a> {
    p: &'a spec::ProxySpec,
    info: ProxyInfo,
    ip: IpAddr,
    cred: creds::Credential,
}

pub async fn run(c: &Client, spec: &Spec, a: &AgentArgs) -> anyhow::Result<i32> {
    let timeout = parse_go_duration(&a.timeout).context("--timeout")?;
    let mode = mode(a)?;
    let proxied = spec.proxy.filter(|_| !a.copy_credentials);
    if proxied.is_none() && (a.login || a.credentials.is_some() || a.adopt_host_credentials) {
        bail!(
            "--login, --credentials and --adopt-host-credentials hand a login to the egress proxy, which {} does not use{}",
            spec.title,
            if a.copy_credentials {
                " with --copy-credentials"
            } else {
                ""
            }
        );
    }
    if let Mode::Reattach(r) = &mode {
        return reattach(c, spec, a, r, timeout).await;
    }
    if let Mode::Worktree(p) = &mode {
        // Fail before creating a VM.
        let ok = std::process::Command::new("git")
            .arg("-C")
            .arg(p)
            .args(["rev-parse", "--show-toplevel"])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .is_ok_and(|s| s.success());
        if !ok {
            bail!("{} is not in a git worktree", p.display());
        }
    }
    if let Mode::Copy(dir) = &mode {
        let abs = std::fs::canonicalize(dir)?;
        if creds::home().is_ok_and(|h| h == abs) {
            bail!("refusing to copy your whole home directory into a VM");
        }
    }

    let group = match &a.hostgroup {
        Some(g) => g.clone(),
        None => vm::default_group(c)
            .await
            .map_err(|e| anyhow::anyhow!("{e:#}; choose one with --hostgroup"))?,
    };
    if let Some(n) = &a.name {
        vm::check_new_name(c, n, &a.tags).await?;
    }

    // Credentials and the proxy are checked before a VM exists.
    let egress = match proxied.as_ref() {
        Some(p) => {
            let (info, ip) = egress::info(c, &group).await?;
            let cred = creds::obtain(
                spec,
                p,
                &creds::Options {
                    login: a.login,
                    credentials: a.credentials.as_deref(),
                    adopt_host: a.adopt_host_credentials,
                    interactive: true,
                },
            )
            .await?
            .context("no credentials")?;
            egress::adopt(c, spec, p, &cred).await?;
            Some(Egress { p, info, ip, cred })
        }
        None => None,
    };

    let req = CreateNodeRequest {
        persistent: !a.rm,
        tags: tags(spec, a),
        ..Default::default()
    };
    let created: CreateNodeResponse = c
        .post(&format!("/hostgroup/{}/nodes", seg(&group)), Some(&req))
        .await
        .context("create the VM")?;
    let host = created.hostname.clone();
    let shown = a.name.clone().unwrap_or_else(|| host.clone());
    eprintln!("Created VM {host} in host group {group}");

    let setup = prepare(c, spec, a, &mode, &host, timeout, egress.as_ref());
    let prepared = tokio::select! {
        r = setup => match r {
            Ok(p) => p,
            Err(e) => {
                if a.rm {
                    remove(c, &host, egress.is_some()).await;
                } else {
                    eprintln!("The VM is kept for inspection: dicer vm delete {shown}");
                }
                return Err(e);
            }
        },
        _ = tokio::signal::ctrl_c() => {
            eprintln!("\nInterrupted; deleting {host}");
            remove(c, &host, egress.is_some()).await;
            return Ok(130);
        }
    };

    if let Mode::Provision = mode {
        let attach = format!("dicer {} {shown}", spec.name);
        println!("Provisioned VM: {host} (no workspace copied)");
        if spec.command.is_some() {
            println!("Push a worktree: dicer wt push {shown} .");
        }
        println!("Attach:          {attach}");
        println!("To delete:       dicer vm delete {shown}");
        return Ok(0);
    }
    let code = attach(c, spec, a, &host, &prepared).await;
    if a.rm {
        remove(c, &host, egress.is_some()).await;
    }
    code
}

/// Everything between creating the VM and attaching.
async fn prepare(
    c: &Client,
    spec: &Spec,
    a: &AgentArgs,
    mode: &Mode,
    host: &str,
    timeout: Duration,
    egress: Option<&Egress<'_>>,
) -> anyhow::Result<Prepared> {
    vm::wait_ready(c, host, false, timeout, Duration::from_millis(100)).await?;
    eprintln!("VM {host} is ready");
    let home = guest::home(c, host, a.uid).await?;

    if let Some(e) = egress {
        let token = egress::create_client(c, host).await?;
        egress::add_rules(c, host, spec, e.p, !a.no_install).await?;
        if !a.no_install {
            egress::install_helper(c, host, &e.info, e.ip, &token).await?;
            eprintln!(
                "Guest traffic goes through the egress proxy at {} (proxy client {host})",
                e.ip
            );
        }
        if let Ok(d) = c.get::<VmDescription>(&format!("/vm/{}", seg(host))).await
            && d.network.mode != "isolated"
        {
            eprintln!(
                "Note: the VM is not in isolated network mode. Its credentials stay on this host either way, but only isolated mode stops it from bypassing the proxy."
            );
        }
    }

    if let Some(cfg) = guest::host_gitconfig() {
        guest::put_file(
            c,
            host,
            a.uid,
            &format!("{home}/.gitconfig"),
            cfg.into_bytes(),
            0o644,
        )
        .await?;
        eprintln!("Synced git identity and preferences");
    }

    match egress {
        Some(e) => write_placeholders(c, spec, a, host, &home, &e.cred, true).await?,
        None if a.copy_credentials => copy_credentials(c, spec, a, host, &home).await?,
        None if spec.command.is_some() => {
            eprintln!("No credentials copied: log in inside the VM, or pass --copy-credentials")
        }
        None => {}
    }

    let dir = match mode {
        Mode::Copy(d) => copy_workspace(c, a, host, &home, d).await?,
        Mode::Worktree(p) => {
            let r = push_worktree(c, host, p).await?;
            eprintln!("Pushed worktree {} (branch {})", r.vm_path, r.branch);
            r.vm_path
        }
        Mode::Provision | Mode::Reattach(_) => home.clone(),
    };

    if !a.no_install {
        if let Some(script) = guest::install_script(spec.install, binary(spec)) {
            eprintln!("Installing {} in {host}", spec.title);
            guest::sh(c, host, Some(0), &script, &[])
                .await?
                .check(&format!("install {}", spec.title))?;
        }
        if a.tmux == Tmux::Remote {
            install_tmux(c, host).await?;
        }
    }

    let script = script_path(&home, spec);
    guest::put_file(
        c,
        host,
        a.uid,
        &script,
        session_script(spec, &dir, egress.is_some()).into_bytes(),
        0o755,
    )
    .await?;
    Ok(Prepared { dir, script })
}

fn binary(spec: &Spec) -> &'static str {
    spec.command
        .and_then(|c| c.split_whitespace().next())
        .unwrap_or("true")
}

async fn install_tmux(c: &Client, host: &str) -> anyhow::Result<()> {
    guest::sh(c, host, Some(0), guest::TMUX_INSTALL, &[])
        .await?
        .check("install tmux in the guest")?;
    Ok(())
}

/// The script a session runs: environment, workspace, agent. Arguments
/// replace the agent.
fn session_script(spec: &Spec, dir: &str, proxied: bool) -> String {
    let mut s = format!(
        "#!/bin/bash\n# Written by `dicer {}`: starts {} in its workspace.\n",
        spec.name, spec.title
    );
    if proxied {
        let p = spec.proxy.expect("proxied agents have a proxy spec");
        for (k, v) in spec::PROXY_ENV.iter().chain(p.env) {
            s.push_str(&format!("export {k}={}\n", guest::quote(v)));
        }
    }
    s.push_str(&format!("cd {} || exit 1\n", guest::quote(dir)));
    s.push_str("if [ \"$#\" -gt 0 ]; then exec \"$@\"; fi\n");
    match spec.command {
        Some(cmd) => s.push_str(&format!("exec {cmd}\n")),
        None => s.push_str("exec \"${SHELL:-/bin/bash}\" -l\n"),
    }
    s
}

/// Placeholder credential files: what the agent needs to believe it is
/// logged in, without a usable token. `fresh` also writes files the agent
/// changes itself (Claude Code's `~/.claude.json`).
async fn write_placeholders(
    c: &Client,
    spec: &Spec,
    a: &AgentArgs,
    host: &str,
    home: &str,
    cred: &creds::Credential,
    fresh: bool,
) -> anyhow::Result<()> {
    let files: Vec<(&str, String)> = match spec.name {
        "codex" => vec![(".codex/auth.json", placeholder::codex(&cred.value)?)],
        "claude" => {
            let mut v = vec![(
                ".claude/.credentials.json",
                placeholder::claude(&cred.value)?,
            )];
            if fresh {
                v.push((
                    ".claude.json",
                    placeholder::claude_state(cred.claude_state.as_deref()),
                ));
            }
            v
        }
        "opencode" => vec![(".local/share/opencode/auth.json", placeholder::opencode())],
        _ => vec![],
    };
    for (rel, data) in files {
        guest::put_file(
            c,
            host,
            a.uid,
            &format!("{home}/{rel}"),
            data.into_bytes(),
            0o600,
        )
        .await?;
    }
    if fresh {
        eprintln!(
            "Wrote placeholder credentials; the proxy adds the real ones (from {})",
            cred.path.display()
        );
    }
    Ok(())
}

/// `--copy-credentials`: the agent's files from the host home, as they
/// are, owned by the guest user. Missing ones are skipped.
async fn copy_credentials(
    c: &Client,
    spec: &Spec,
    a: &AgentArgs,
    host: &str,
    home: &str,
) -> anyhow::Result<()> {
    let local_home = creds::home()?;
    let mut copied = vec![];
    for rel in spec.copy {
        let src = local_home.join(rel);
        let Ok(md) = std::fs::metadata(&src) else {
            continue;
        };
        let dest = format!("{home}/{rel}");
        let mut args = cp_args(a);
        let local = if md.is_dir() {
            args.recursive = true;
            args.mode = Some("tar".into());
            format!("{}/.", src.display())
        } else {
            args.permissions = Some(format!("{:04o}", md.permissions().mode() & 0o777));
            src.display().to_string()
        };
        cp::upload(c, &args, host, &local, &dest)
            .await
            .with_context(|| format!("copy {}", src.display()))?;
        // Keep the directory holding credentials private.
        let private = if md.is_dir() {
            Some(dest.clone())
        } else {
            Path::new(&dest)
                .parent()
                .map(|p| p.display().to_string())
                .filter(|p| p != home)
        };
        if let Some(p) = private {
            guest::sh(
                c,
                host,
                a.uid,
                &format!("chmod 700 {}", guest::quote(&p)),
                &[],
            )
            .await?
            .check("chmod")?;
        }
        copied.push(format!("~/{rel}"));
    }
    if copied.is_empty() {
        eprintln!("No {} credential files found to copy", spec.title);
    } else {
        eprintln!(
            "Copied {} into the VM: {}",
            if copied.len() == 1 {
                "a credential file"
            } else {
                "credential files"
            },
            copied.join(", ")
        );
    }
    Ok(())
}

fn cp_args(a: &AgentArgs) -> CpArgs {
    CpArgs {
        src: String::new(),
        dst: String::new(),
        recursive: false,
        mode: None,
        uid: a.uid,
        gid: None,
        permissions: None,
        exclude: vec![],
    }
}

/// `.dicerignore` (or SlicerVM's `.slicerignore`) as exclusion globs.
fn ignore_patterns(dir: &Path) -> Vec<String> {
    let text = [".dicerignore", ".slicerignore"]
        .iter()
        .find_map(|f| std::fs::read_to_string(dir.join(f)).ok())
        .unwrap_or_default();
    let mut out = vec![];
    for line in text.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        if l.starts_with('!') {
            eprintln!("Ignoring {l:?} in the ignore file: negation is not supported");
            continue;
        }
        out.push(l.trim_start_matches('/').to_string());
    }
    out
}

/// Copy a directory to the same place relative to the guest home (or to
/// `~/NAME` when it is outside your home).
async fn copy_workspace(
    c: &Client,
    a: &AgentArgs,
    host: &str,
    home: &str,
    dir: &Path,
) -> anyhow::Result<String> {
    let abs = std::fs::canonicalize(dir).with_context(|| format!("resolve {}", dir.display()))?;
    let rel = creds::home()
        .ok()
        .and_then(|h| abs.strip_prefix(&h).ok().map(Path::to_path_buf))
        .filter(|r| !r.as_os_str().is_empty())
        .or_else(|| abs.file_name().map(PathBuf::from))
        .context("the directory has no name")?;
    let dest = format!("{home}/{}", rel.display());
    let mut args = cp_args(a);
    args.recursive = true;
    args.mode = Some("tar".into());
    args.exclude = ignore_patterns(&abs);
    eprintln!("Copying {} to {host}:{dest}", abs.display());
    cp::upload(c, &args, host, &format!("{}/.", abs.display()), &dest)
        .await
        .context("copy the workspace")?;
    Ok(dest)
}

async fn attach(
    c: &Client,
    spec: &Spec,
    a: &AgentArgs,
    host: &str,
    p: &Prepared,
) -> anyhow::Result<i32> {
    session::attach(
        c,
        a.tmux,
        &Target {
            host,
            uid: a.uid,
            name: spec.name,
            script: &p.script,
            dir: &p.dir,
            command: a.agent_cmd.as_deref(),
        },
    )
    .await
}

/// Delete the VM and its proxy client.
async fn remove(c: &Client, host: &str, proxied: bool) {
    match c.resolve_node(host).await {
        Ok(n) => {
            let path = format!(
                "/hostgroup/{}/nodes/{}",
                seg(&n.host_group),
                seg(&n.hostname)
            );
            match c.delete::<DeleteResponse>(&path).await {
                Ok(r) if r.error.is_empty() => eprintln!("Deleted VM {host}"),
                Ok(r) => eprintln!("Deleting VM {host}: {}", r.error),
                Err(e) => eprintln!("Deleting VM {host}: {e:#}"),
            }
        }
        Err(e) => eprintln!("Deleting VM {host}: {e:#}"),
    }
    if proxied && let Err(e) = egress::delete_client(c, host).await {
        eprintln!("Deleting proxy client {host}: {e:#}");
    }
}

async fn reattach(
    c: &Client,
    spec: &Spec,
    a: &AgentArgs,
    reference: &str,
    timeout: Duration,
) -> anyhow::Result<i32> {
    if a.name.is_some() || !a.tags.is_empty() || a.hostgroup.is_some() {
        bail!(
            "--name, --tag and --hostgroup apply to new VMs; {reference:?} is not a directory, so it is taken as an existing VM"
        );
    }
    let node = c
        .resolve_node(reference)
        .await
        .with_context(|| format!("{reference:?} is neither a directory nor a VM"))?;
    let host = node.hostname.clone();
    vm::wait_ready(c, &host, false, timeout, Duration::from_millis(100)).await?;
    let home = guest::home(c, &host, a.uid).await?;
    let script = script_path(&home, spec);
    let found = guest::sh(
        c,
        &host,
        a.uid,
        &format!("test -f {}", guest::quote(&script)),
        &[],
    )
    .await?;
    if found.code != 0 {
        bail!(
            "VM {host} was not set up with `dicer {}` (no {script})",
            spec.name
        );
    }

    // A proxied VM: refresh the secret if the login changed, and the
    // placeholders (Codex refreshes a login it thinks is old).
    let mut proxied = false;
    if let Some(p) = spec.proxy.as_ref().filter(|_| !a.copy_credentials) {
        match egress::client_exists(c, &host).await {
            Ok(true) => {
                proxied = true;
                let cred = creds::obtain(
                    spec,
                    p,
                    &creds::Options {
                        login: a.login,
                        credentials: a.credentials.as_deref(),
                        adopt_host: a.adopt_host_credentials,
                        interactive: false,
                    },
                )
                .await?;
                // Without a login on this host the proxy keeps what it has.
                if let Some(cred) = cred {
                    egress::adopt(c, spec, p, &cred).await?;
                    write_placeholders(c, spec, a, &host, &home, &cred, false).await?;
                }
            }
            Ok(false) => {}
            Err(e) => eprintln!("Warning: the egress proxy is not reachable: {e:#}"),
        }
    }
    if a.tmux == Tmux::Remote && !a.no_install {
        install_tmux(c, &host).await?;
    }
    let dir = guest::sh(
        c,
        &host,
        a.uid,
        &format!(
            "sed -n \"s/^cd '\\(.*\\)' || exit 1$/\\1/p\" {}",
            guest::quote(&script)
        ),
        &[],
    )
    .await
    .ok()
    .map(|o| o.stdout.trim().to_string())
    .filter(|d| !d.is_empty())
    .unwrap_or(home);
    let p = Prepared { dir, script };
    let code = attach(c, spec, a, &host, &p).await;
    if a.rm {
        remove(c, &host, proxied).await;
    }
    code
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn script_quotes_and_exports() {
        let s = session_script(&CLAUDE, "/home/u/it's", true);
        assert!(
            s.contains("export NODE_EXTRA_CA_CERTS='/runner/ca.crt'\n"),
            "{s}"
        );
        assert!(s.contains("export DISABLE_AUTOUPDATER='1'\n"));
        assert!(s.contains(r"cd '/home/u/it'\''s' || exit 1"));
        assert!(s.ends_with("exec claude --dangerously-skip-permissions\n"));
        let w = session_script(&WORKSPACE, "/w", false);
        assert!(!w.contains("export") && w.ends_with("-l\n"));
    }

    #[test]
    fn secret_names() {
        let p = COPILOT.proxy.unwrap();
        let names: Vec<String> = egress::secrets(&COPILOT, &p)
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(
            names,
            [
                "dicer-copilot",
                "dicer-copilot-individual",
                "dicer-copilot-github"
            ]
        );
    }
}
