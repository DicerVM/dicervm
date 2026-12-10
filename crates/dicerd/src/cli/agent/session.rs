//! Attaching to the agent: directly, in tmux in the guest, or in tmux on
//! the host.

use super::super::{
    client::{Client, query, seg},
    shell::Session,
};
use super::guest::quote;
use anyhow::{Context, bail};
use std::io::IsTerminal;

/// Session mode (`--tmux`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, clap::ValueEnum)]
pub enum Tmux {
    /// Run the agent directly on a terminal in the guest.
    None,
    /// tmux on this host: the agent in one pane, a shell in the VM in the
    /// other.
    Local,
    /// tmux in the guest, so the agent keeps running when you detach.
    Remote,
}

pub struct Target<'a> {
    pub host: &'a str,
    pub uid: Option<u32>,
    /// tmux session name (the agent's name).
    pub name: &'a str,
    /// The session script in the guest.
    pub script: &'a str,
    /// Working directory, for the extra shell of `--tmux local`.
    pub dir: &'a str,
    /// Run this shell command instead of the agent.
    pub command: Option<&'a str>,
}

impl Target<'_> {
    /// argv in the guest: a login bash running the session script.
    fn argv(&self) -> Vec<String> {
        let mut v = vec!["/bin/bash".to_string(), "-l".into(), self.script.into()];
        if let Some(cmd) = self.command {
            v.extend(["/bin/bash".into(), "-c".into(), cmd.into()]);
        }
        v
    }
}

/// Attach and return the session's exit code.
pub async fn attach(c: &Client, mode: Tmux, t: &Target<'_>) -> anyhow::Result<i32> {
    let tty = std::io::stdin().is_terminal();
    if mode != Tmux::None && !tty {
        bail!("--tmux needs a terminal");
    }
    match mode {
        Tmux::None => run_on_pty(c, t, &t.argv()).await,
        Tmux::Remote => {
            let mut argv: Vec<String> = ["tmux", "new-session", "-A", "-s", t.name]
                .iter()
                .map(|s| s.to_string())
                .collect();
            argv.extend(t.argv());
            run_on_pty(c, t, &argv).await
        }
        Tmux::Local => local(c, t).await,
    }
}

/// Run argv on a guest terminal over the shell WebSocket (command mode).
async fn run_on_pty(c: &Client, t: &Target<'_>, argv: &[String]) -> anyhow::Result<i32> {
    let uid = t.uid.map(|u| u.to_string());
    let mut q: Vec<(&str, &str)> = vec![("cmd", argv[0].as_str())];
    q.extend(argv[1..].iter().map(|a| ("args", a.as_str())));
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    let session = Session {
        tty: std::io::stdin().is_terminal(),
        bootstrap: None,
        announce: false,
    };
    let code = session
        .run(c, &format!("/vm/{}/shell{}", seg(t.host), query(q)))
        .await?;
    Ok(code.unwrap_or(0))
}

/// `--tmux local`: a tmux session on this host with the agent in the left
/// pane and a shell in the VM on the right. Both panes run this `dicer`
/// binary.
async fn local(c: &Client, t: &Target<'_>) -> anyhow::Result<i32> {
    let exe = std::env::current_exe().context("find the dicer binary")?;
    let exe = quote(&exe.to_string_lossy());
    let uid = t.uid.map(|u| format!(" --uid {u}")).unwrap_or_default();
    let session = format!("dicer-{}", t.host);
    let exists = tokio::process::Command::new("tmux")
        .args(["has-session", "-t", &session])
        .stderr(std::process::Stdio::null())
        .status()
        .await;
    let exists = match exists {
        Ok(s) => s.success(),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            bail!("--tmux local needs tmux on this host")
        }
        Err(e) => return Err(e.into()),
    };
    if !exists {
        let agent = format!(
            "{exe} vm exec --tty{uid} --shell '' {} -- {}",
            quote(t.host),
            t.argv()
                .iter()
                .map(|a| quote(a))
                .collect::<Vec<_>>()
                .join(" ")
        );
        let shell = format!(
            "{exe} vm shell{uid} --cwd {} {}",
            quote(t.dir),
            quote(t.host)
        );
        let mut cmd = tokio::process::Command::new("tmux");
        cmd.args(["new-session", "-d", "-s", &session]);
        for (k, v) in c.child_env() {
            cmd.arg("-e").arg(format!("{k}={v}"));
        }
        cmd.arg(&agent)
            .args([";", "split-window", "-h", "-t", &session])
            .arg(&shell)
            .args([";", "select-pane", "-L"]);
        let st = cmd.status().await.context("run tmux")?;
        if !st.success() {
            bail!("tmux new-session failed ({st})");
        }
    }
    // Attach even from inside tmux (as a nested client).
    let st = tokio::process::Command::new("tmux")
        .args(["attach-session", "-t", &session])
        .env_remove("TMUX")
        .status()
        .await
        .context("run tmux")?;
    Ok(st.code().unwrap_or(1))
}
