//! `vm exec` and the `vm bg` background exec family.

use super::{
    client::{Client, check, query, seg},
    output::{age, parse_size, print_json, table},
};
use anyhow::{Context, bail};
use base64::Engine;
use clap::{ArgAction, Args, Subcommand};
use dicer_types::{
    exec::{
        BgExecInfo, BgExecStarted, ExecFrame, KillRequest, KillResponse, ReapResponse,
        WaitExitResponse, frame_type,
    },
    parse_go_duration,
};
use futures::StreamExt;
use reqwest::Method;
use std::{
    io::{IsTerminal, Write},
    time::{Duration, Instant},
};

#[derive(Args)]
pub struct ExecArgs {
    /// VM hostname or name.
    pub host: String,
    /// Run as this uid (default: the guest's non-root user; 0 is root).
    #[arg(long)]
    pub uid: Option<u32>,
    /// Run with this gid.
    #[arg(long)]
    pub gid: Option<u32>,
    /// Working directory (`~` is the user's home).
    #[arg(long)]
    pub cwd: Option<String>,
    /// Shell that interprets the command; empty runs it directly.
    #[arg(long, short = 's', default_value = "/bin/bash")]
    pub shell: String,
    /// Environment variable KEY=VALUE (repeatable).
    #[arg(long, short = 'e')]
    pub env: Vec<String>,
    /// Stream local stdin to the command. Default: attach when stdin is a file,
    /// or a pipe or socket that already has data or is closed.
    #[arg(long, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub stdin: Option<bool>,
    /// Run the command on a terminal (PTY) in the guest, for interactive
    /// programs. stdout and stderr are merged.
    #[arg(long, short = 't')]
    pub tty: bool,
    /// Command and arguments.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true, required = true)]
    pub command: Vec<String>,
}

#[derive(Subcommand)]
pub enum BgCmd {
    /// Start a command that keeps running after the client exits.
    Exec(BgExecArgs),
    /// List background commands.
    #[command(visible_alias = "ls")]
    List(super::vm::HostJson),
    /// Show one background command as JSON.
    Info(BgIdArgs),
    /// Print a background command's output.
    Logs(BgLogsArgs),
    /// Signal a background command.
    Kill(BgKillArgs),
    /// Wait for a background command to exit.
    Wait(BgWaitArgs),
    /// Free an exited background command's record and output buffer.
    #[command(visible_aliases = ["rm", "reap"])]
    Remove(BgIdArgs),
}

#[derive(Args)]
pub struct BgExecArgs {
    /// VM hostname or name.
    pub host: String,
    /// Run as this uid (default: the guest's non-root user).
    #[arg(long)]
    pub uid: Option<u32>,
    /// Run with this gid.
    #[arg(long)]
    pub gid: Option<u32>,
    /// Working directory.
    #[arg(long)]
    pub cwd: Option<String>,
    /// Environment variable KEY=VALUE (repeatable).
    #[arg(long, short = 'e')]
    pub env: Vec<String>,
    /// Shell that interprets the command (default: run directly).
    #[arg(long, short = 's', default_value = "")]
    pub shell: String,
    /// Program to run (explicit form; not with positional arguments or --shell).
    #[arg(long = "cmd", short = 'c')]
    pub cmd: Option<String>,
    /// Argument for --cmd (repeatable, order kept).
    #[arg(long = "arg", short = 'a', allow_hyphen_values = true)]
    pub args: Vec<String>,
    /// Output ring buffer size, e.g. 4M (default 1M).
    #[arg(long)]
    pub ring_bytes: Option<String>,
    /// Stream the output until the command exits, then exit with its code.
    #[arg(long, short = 'f')]
    pub follow: bool,
    /// Print the launch response as JSON.
    #[arg(long)]
    pub json: bool,
    /// Command and arguments.
    #[arg(trailing_var_arg = true, allow_hyphen_values = true)]
    pub command: Vec<String>,
}

#[derive(Args)]
pub struct BgIdArgs {
    /// VM hostname or name.
    pub host: String,
    /// Exec ID.
    pub id: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct BgLogsArgs {
    /// VM hostname or name.
    pub host: String,
    /// Exec ID.
    pub id: String,
    /// Keep streaming until the command exits.
    #[arg(long, short = 'f')]
    pub follow: bool,
    /// Start at this frame ID.
    #[arg(long)]
    pub from_id: Option<u64>,
}

#[derive(Args)]
pub struct BgKillArgs {
    /// VM hostname or name.
    pub host: String,
    /// Exec ID.
    pub id: String,
    /// Signal name.
    #[arg(long, default_value = "TERM")]
    pub signal: String,
    /// Time before escalating to KILL (Go duration).
    #[arg(long, default_value = "5s")]
    pub grace: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct BgWaitArgs {
    /// VM hostname or name.
    pub host: String,
    /// Exec ID.
    pub id: String,
    /// Give up after this long (Go duration).
    #[arg(long, default_value = "5m")]
    pub timeout: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

/// Decide whether to stream local stdin, the way the Slicer CLI does.
fn attach_stdin(flag: Option<bool>) -> bool {
    use nix::{
        poll::{PollFd, PollFlags, PollTimeout, poll},
        sys::stat::{SFlag, fstat},
    };
    use std::os::fd::AsFd;
    if let Some(f) = flag {
        return f;
    }
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return false;
    }
    let fd = stdin.as_fd();
    let Ok(st) = fstat(fd) else { return false };
    let kind = SFlag::from_bits_truncate(st.st_mode) & SFlag::S_IFMT;
    if kind == SFlag::S_IFREG {
        return true;
    }
    if kind == SFlag::S_IFIFO || kind == SFlag::S_IFSOCK {
        let mut fds = [PollFd::new(fd, PollFlags::POLLIN)];
        return poll(&mut fds, PollTimeout::ZERO).is_ok_and(|n| n > 0);
    }
    false
}

fn stdin_body() -> reqwest::Body {
    reqwest::Body::wrap_stream(tokio_util::io::ReaderStream::new(tokio::io::stdin()))
}

/// Decode a frame's payload.
/// Output may be in `data` (background logs) or in `stdout`/`stderr`.
pub(super) fn frame_data(f: &ExecFrame, field: &str) -> anyhow::Result<Vec<u8>> {
    if f.encoding == "base64" {
        Ok(base64::engine::general_purpose::STANDARD
            .decode(field.trim())
            .context("invalid base64 in output frame")?)
    } else {
        Ok(field.as_bytes().to_vec())
    }
}

/// Copy NDJSON exec frames to stdout/stderr. Returns the terminal frame, if any.
async fn pump_frames(res: reqwest::Response) -> anyhow::Result<Option<ExecFrame>> {
    let mut stream = res.bytes_stream();
    let mut buf: Vec<u8> = Vec::new();
    let mut out = std::io::stdout();
    let mut err = std::io::stderr();
    loop {
        while let Some(pos) = buf.iter().position(|&b| b == b'\n') {
            let line: Vec<u8> = buf.drain(..=pos).collect();
            let line = line.trim_ascii();
            if line.is_empty() {
                continue;
            }
            let f: ExecFrame = serde_json::from_slice(line)
                .with_context(|| format!("bad frame: {}", String::from_utf8_lossy(line)))?;
            match f.kind.as_str() {
                frame_type::STDOUT if !f.data.is_empty() => {
                    out.write_all(&frame_data(&f, &f.data)?)?;
                    out.flush()?;
                }
                frame_type::STDERR if !f.data.is_empty() => {
                    err.write_all(&frame_data(&f, &f.data)?)?;
                    err.flush()?;
                }
                frame_type::GAP => {
                    eprintln!(
                        "[gap: {} bytes in {} frames dropped{}]",
                        f.dropped_bytes,
                        f.dropped_frames,
                        if f.message.is_empty() {
                            String::new()
                        } else {
                            format!(": {}", f.message)
                        }
                    );
                }
                _ => {}
            }
            if !f.stdout.is_empty() {
                out.write_all(&frame_data(&f, &f.stdout)?)?;
                out.flush()?;
            }
            if !f.stderr.is_empty() {
                err.write_all(&frame_data(&f, &f.stderr)?)?;
                err.flush()?;
            }
            if f.is_terminal() {
                return Ok(Some(f));
            }
        }
        match stream.next().await {
            Some(chunk) => buf.extend_from_slice(&chunk.context("reading output stream")?),
            None => {
                if !buf.trim_ascii().is_empty() {
                    buf.push(b'\n');
                    continue;
                }
                return Ok(None);
            }
        }
    }
}

/// Exit code for a terminal frame; prints its error.
fn exit_code(f: &ExecFrame) -> i32 {
    if !f.error.is_empty() {
        eprintln!("Error: {}", f.error);
        return if f.exit_code != 0 { f.exit_code } else { 1 };
    }
    f.exit_code
}

pub async fn exec(c: &Client, a: &ExecArgs) -> anyhow::Result<i32> {
    if a.tty {
        return exec_tty(c, a).await;
    }
    let host = c.resolve(&a.host).await?;
    let (cmd, args) = a.command.split_first().context("no command given")?;
    let stdin = attach_stdin(a.stdin);
    let uid = a.uid.map(|u| u.to_string());
    let gid = a.gid.map(|g| g.to_string());
    let mut q: Vec<(&str, &str)> = vec![("cmd", cmd.as_str()), ("stdio", "base64")];
    q.extend(args.iter().map(|s| ("args", s.as_str())));
    q.extend(a.env.iter().map(|s| ("env", s.as_str())));
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    if let Some(g) = &gid {
        q.push(("gid", g));
    }
    if let Some(cwd) = &a.cwd {
        q.push(("cwd", cwd));
    }
    if !a.shell.is_empty() {
        q.push(("shell", &a.shell));
    }
    if stdin {
        q.push(("stdin", "true"));
    }
    let mut rb = c.request(
        Method::POST,
        &format!("/vm/{}/exec{}", seg(&host), query(q)),
    );
    if stdin {
        rb = rb
            .header("content-type", "application/octet-stream")
            .body(stdin_body());
    }
    let res = c.send(rb).await?;
    match pump_frames(res).await? {
        Some(f) => Ok(exit_code(&f)),
        None => bail!("the connection closed before the command exited"),
    }
}

/// `vm exec --tty`: the command runs on a guest PTY through the shell
/// WebSocket in command mode (a DicerVM extension), so the NDJSON exec API
/// stays as the SDKs expect it.
async fn exec_tty(c: &Client, a: &ExecArgs) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let (cmd, args) = a.command.split_first().context("no command given")?;
    let uid = a.uid.map(|u| u.to_string());
    let gid = a.gid.map(|g| g.to_string());
    let mut q: Vec<(&str, &str)> = vec![("cmd", cmd.as_str())];
    q.extend(args.iter().map(|s| ("args", s.as_str())));
    q.extend(a.env.iter().map(|s| ("env", s.as_str())));
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    if let Some(g) = &gid {
        q.push(("gid", g));
    }
    if let Some(cwd) = &a.cwd {
        q.push(("cwd", cwd));
    }
    if !a.shell.is_empty() {
        q.push(("shell", &a.shell));
    }
    let session = super::shell::Session {
        tty: std::io::stdin().is_terminal(),
        bootstrap: None,
        announce: false,
    };
    match session
        .run(c, &format!("/vm/{}/shell{}", seg(&host), query(q)))
        .await?
    {
        Some(code) => Ok(code),
        None => {
            bail!("the guest agent did not report an exit code; it may be too old for exec --tty")
        }
    }
}

async fn bg_info(c: &Client, host: &str, id: &str) -> anyhow::Result<BgExecInfo> {
    c.get(&format!("/vm/{}/exec/{}", seg(host), seg(id))).await
}

async fn follow_logs(
    c: &Client,
    host: &str,
    id: &str,
    follow: bool,
    from_id: Option<u64>,
) -> anyhow::Result<Option<ExecFrame>> {
    let from = from_id.map(|n| n.to_string());
    let mut q = vec![];
    if follow {
        q.push(("follow", "true"));
    }
    if let Some(f) = &from {
        q.push(("from_id", f.as_str()));
    }
    let res = c
        .send(c.request(
            Method::GET,
            &format!("/vm/{}/exec/{}/logs{}", seg(host), seg(id), query(q)),
        ))
        .await?;
    pump_frames(res).await
}

pub async fn bg(c: &Client, cmd: BgCmd) -> anyhow::Result<i32> {
    match cmd {
        BgCmd::Exec(a) => bg_exec(c, &a).await,
        BgCmd::List(a) => {
            let host = c.resolve(&a.host).await?;
            let list: Vec<BgExecInfo> = c.get(&format!("/vm/{}/exec", seg(&host))).await?;
            if a.json {
                print_json(&list)?;
                return Ok(0);
            }
            let now = chrono::Utc::now();
            let rows: Vec<Vec<String>> = list
                .iter()
                .map(|i| {
                    let state = if i.running {
                        "running".to_string()
                    } else if !i.signal.is_empty() {
                        format!("exited ({})", i.signal)
                    } else {
                        format!("exited ({})", i.exit_code.unwrap_or_default())
                    };
                    let mut command = i.command.clone();
                    for arg in &i.args {
                        command.push(' ');
                        command.push_str(arg);
                    }
                    vec![
                        i.exec_id.clone(),
                        i.pid.to_string(),
                        state,
                        age(now - i.started_at),
                        command,
                    ]
                })
                .collect();
            table(&["EXEC ID", "PID", "STATUS", "AGE", "COMMAND"], &rows);
            Ok(0)
        }
        BgCmd::Info(a) => {
            let host = c.resolve(&a.host).await?;
            print_json(&bg_info(c, &host, &a.id).await?)?;
            Ok(0)
        }
        BgCmd::Logs(a) => {
            let host = c.resolve(&a.host).await?;
            let last = follow_logs(c, &host, &a.id, a.follow, a.from_id).await?;
            Ok(match (a.follow, last) {
                (true, Some(f)) => exit_code(&f),
                _ => 0,
            })
        }
        BgCmd::Kill(a) => {
            let host = c.resolve(&a.host).await?;
            let grace = parse_go_duration(&a.grace)?;
            let req = KillRequest {
                signal: a.signal.clone(),
                grace_ms: grace.as_millis() as i64,
            };
            let res: KillResponse = c
                .post(
                    &format!("/vm/{}/exec/{}/kill", seg(&host), seg(&a.id)),
                    Some(&req),
                )
                .await?;
            if a.json {
                print_json(&res)?;
            } else {
                println!(
                    "Sent {} to {} (pid {})",
                    res.signal_sent, res.exec_id, res.pid
                );
            }
            Ok(0)
        }
        BgCmd::Wait(a) => {
            let host = c.resolve(&a.host).await?;
            let timeout = parse_go_duration(&a.timeout)?;
            let deadline = Instant::now() + timeout;
            loop {
                let left = deadline.saturating_duration_since(Instant::now());
                let secs = left.as_secs().clamp(1, 600);
                let res: WaitExitResponse = c
                    .get(&format!(
                        "/vm/{}/exec/{}/wait-exit?timeout={secs}",
                        seg(&host),
                        seg(&a.id)
                    ))
                    .await?;
                if !res.timed_out && !res.running {
                    if a.json {
                        print_json(&res)?;
                    } else if !res.signal.is_empty() {
                        println!("{} exited on signal {}", res.exec_id, res.signal);
                    } else {
                        println!(
                            "{} exited with code {}",
                            res.exec_id,
                            res.exit_code.unwrap_or_default()
                        );
                    }
                    return Ok(0);
                }
                if Instant::now() >= deadline {
                    if a.json {
                        print_json(&res)?;
                    }
                    bail!("timed out after {timeout:?} waiting for {}", a.id);
                }
            }
        }
        BgCmd::Remove(a) => {
            let host = c.resolve(&a.host).await?;
            let res: ReapResponse = c
                .delete(&format!("/vm/{}/exec/{}", seg(&host), seg(&a.id)))
                .await?;
            if a.json {
                print_json(&res)?;
            } else {
                println!("Removed {}", res.exec_id);
            }
            Ok(0)
        }
    }
}

async fn bg_exec(c: &Client, a: &BgExecArgs) -> anyhow::Result<i32> {
    let (cmd, args): (String, Vec<String>) = match &a.cmd {
        Some(cmd) => {
            if !a.command.is_empty() {
                bail!("--cmd cannot be combined with a positional command");
            }
            if !a.shell.is_empty() {
                bail!("--cmd cannot be combined with --shell");
            }
            (cmd.clone(), a.args.clone())
        }
        None => {
            if !a.args.is_empty() {
                bail!("--arg needs --cmd");
            }
            let Some((cmd, rest)) = a.command.split_first() else {
                bail!("no command given");
            };
            if a.shell.is_empty() && rest.is_empty() && cmd.contains(char::is_whitespace) {
                bail!(
                    "{cmd:?} is not a program name; pass separate arguments, or use --shell /bin/bash for a shell command"
                );
            }
            (cmd.clone(), rest.to_vec())
        }
    };
    let host = c.resolve(&a.host).await?;
    let ring = a
        .ring_bytes
        .as_deref()
        .map(parse_size)
        .transpose()?
        .map(|n| n.to_string());
    let uid = a.uid.map(|u| u.to_string());
    let gid = a.gid.map(|g| g.to_string());
    let mut q: Vec<(&str, &str)> = vec![("background", "true"), ("cmd", cmd.as_str())];
    q.extend(args.iter().map(|s| ("args", s.as_str())));
    q.extend(a.env.iter().map(|s| ("env", s.as_str())));
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    if let Some(g) = &gid {
        q.push(("gid", g));
    }
    if let Some(cwd) = &a.cwd {
        q.push(("cwd", cwd));
    }
    if !a.shell.is_empty() {
        q.push(("shell", &a.shell));
    }
    if let Some(r) = &ring {
        q.push(("ring_bytes", r));
    }
    let res = c
        .send(c.request(
            Method::POST,
            &format!("/vm/{}/exec{}", seg(&host), query(q)),
        ))
        .await?;
    let started: BgExecStarted = super::client::json(check(res).await?).await?;
    if a.json {
        print_json(&started)?;
    } else {
        // With --follow, stdout carries the command's output.
        let mut w: Box<dyn Write> = if a.follow {
            Box::new(std::io::stderr())
        } else {
            Box::new(std::io::stdout())
        };
        writeln!(w, "Exec ID:    {}", started.exec_id)?;
        writeln!(w, "PID:        {}", started.pid)?;
        writeln!(w, "Started:    {}", started.started_at.to_rfc3339())?;
        writeln!(w, "Ring bytes: {}", started.ring_bytes)?;
    }
    if a.follow {
        // Give a fast command's exit frame a moment if the stream ends early.
        let last = follow_logs(c, &host, &started.exec_id, true, None).await?;
        return match last {
            Some(f) => Ok(exit_code(&f)),
            None => {
                tokio::time::sleep(Duration::from_millis(50)).await;
                let info = bg_info(c, &host, &started.exec_id).await?;
                Ok(info.exit_code.unwrap_or(0))
            }
        };
    }
    Ok(0)
}
