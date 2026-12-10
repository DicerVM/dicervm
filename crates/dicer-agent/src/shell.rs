//! `/v1/shell`: an interactive login shell on a PTY, framed per the SlicerVM
//! shell protocol (`[type:u8][len:u32 BE][payload]`).
//!
//! DicerVM extension: with `cmd` (plus optional repeated `args` and `env`)
//! the PTY runs that command instead of a login shell, through
//! `<shell> -lc` when `shell` is set or directly otherwise, and the server
//! sends an [`proto::EXIT`] frame with its exit code before
//! [`proto::SESSION_CLOSE`]. SlicerVM clients never send `cmd`.

use crate::{error::ApiError, exec::url_pairs, process, user};
use axum::{
    extract::{
        RawQuery,
        ws::{Message, WebSocket, WebSocketUpgrade},
    },
    response::Response,
};
use dicer_types::shell as proto;
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

#[derive(Debug, Default)]
struct ShellQuery {
    shell: String,
    uid: Option<u32>,
    gid: Option<u32>,
    cwd: String,
    /// Command mode (DicerVM extension): run this instead of a login shell.
    cmd: String,
    args: Vec<String>,
    env: Vec<String>,
}

fn parse(raw: Option<String>) -> Result<ShellQuery, ApiError> {
    let mut q = ShellQuery::default();
    for (k, v) in url_pairs(&raw.unwrap_or_default()) {
        match k.as_str() {
            "shell" => q.shell = v,
            "cwd" => q.cwd = v,
            "cmd" | "command" => q.cmd = v,
            "args" | "arg" => q.args.push(v),
            "env" => q.env.push(v),
            "uid" if !v.is_empty() => {
                q.uid = Some(
                    v.parse()
                        .map_err(|_| ApiError::bad_request("invalid uid"))?,
                )
            }
            "gid" if !v.is_empty() => {
                q.gid = Some(
                    v.parse()
                        .map_err(|_| ApiError::bad_request("invalid gid"))?,
                )
            }
            _ => {}
        }
    }
    Ok(q)
}

/// `GET /v1/shell` (WebSocket upgrade).
pub async fn shell(ws: WebSocketUpgrade, RawQuery(raw): RawQuery) -> Result<Response, ApiError> {
    let q = parse(raw)?;
    Ok(ws.on_upgrade(move |socket| async move {
        if let Err(e) = session(socket, q).await {
            tracing::debug!("shell session ended: {e:#}");
        }
    }))
}

/// Program, arguments and argv[0] override for the session.
fn command_for(q: &ShellQuery, login_shell: &str) -> (String, Vec<String>, Option<String>) {
    if q.cmd.is_empty() {
        let arg0 = std::path::Path::new(login_shell)
            .file_name()
            .map(|n| format!("-{}", n.to_string_lossy()));
        return (login_shell.to_string(), vec![], arg0);
    }
    if q.shell.is_empty() {
        return (q.cmd.clone(), q.args.clone(), None);
    }
    let line = std::iter::once(q.cmd.clone())
        .chain(q.args.iter().map(|a| process::shell_quote(a)))
        .collect::<Vec<_>>()
        .join(" ");
    (q.shell.clone(), vec!["-lc".into(), line], None)
}

async fn session(socket: WebSocket, q: ShellQuery) -> anyhow::Result<()> {
    let who = user::resolve(q.uid, q.gid);
    let login_shell = {
        let s = who.shell.to_string_lossy().into_owned();
        if s.is_empty() || s.ends_with("nologin") || s.ends_with("false") {
            "/bin/bash".to_string()
        } else {
            s
        }
    };
    let shell_path = if q.cmd.is_empty() && !q.shell.is_empty() {
        q.shell.clone()
    } else {
        login_shell
    };
    let cwd = if q.cwd.is_empty() {
        who.home.clone()
    } else {
        user::expand_tilde(&q.cwd, &who.home)
    };
    let (program, args, arg0) = command_for(&q, &shell_path);
    let command_mode = !q.cmd.is_empty();
    let (pty, pts) = pty_process::open()?;
    pty.resize(pty_process::Size::new(24, 80))?;
    let hook = process::switch_user_hook(&who, false);
    let mut cmd = pty_process::Command::new(&program)
        .args(&args)
        .env_clear()
        .env("PATH", process::DEFAULT_PATH)
        .env("HOME", &who.home)
        .env("USER", &who.name)
        .env("LOGNAME", &who.name)
        .env("SHELL", &shell_path)
        .env("TERM", "xterm-256color")
        .env("LANG", "C.UTF-8")
        .current_dir(if cwd.is_dir() { cwd } else { "/".into() });
    for kv in &q.env {
        if let Some((k, v)) = kv.split_once('=') {
            cmd = cmd.env(k, v);
        }
    }
    if let Some(n) = arg0 {
        cmd = cmd.arg0(n); // login shell
    }
    // SAFETY: the hook only makes async-signal-safe syscalls.
    let cmd = unsafe { cmd.pre_exec(hook) };
    let (mut ws_tx, mut ws_rx) = socket.split();
    let mut child = match cmd.spawn(pts) {
        Ok(c) => c,
        Err(e) if command_mode => {
            let msg = format!("dicer-agent: failed to start {program}: {e}\r\n");
            let code = match &e {
                pty_process::Error::Io(io) => process::launch_error_code(io),
                _ => 1,
            };
            let _ = ws_tx
                .send(Message::Binary(
                    proto::encode(proto::DATA, msg.as_bytes()).into(),
                ))
                .await;
            let _ = ws_tx
                .send(Message::Binary(
                    proto::encode(proto::EXIT, &code.to_be_bytes()).into(),
                ))
                .await;
            let _ = ws_tx
                .send(Message::Binary(
                    proto::encode(proto::SESSION_CLOSE, &[]).into(),
                ))
                .await;
            let _ = ws_tx.close().await;
            return Ok(());
        }
        Err(e) => return Err(e.into()),
    };

    let (mut pty_r, mut pty_w) = pty.into_split();
    let mut buf = vec![0u8; 32 * 1024];
    let mut status = None;
    // Once the child has exited, keep copying output until the PTY closes,
    // but not forever: a background process may still hold it open.
    let drain = tokio::time::sleep(std::time::Duration::from_secs(86400));
    tokio::pin!(drain);
    let mut client_gone = false;
    loop {
        tokio::select! {
            n = pty_r.read(&mut buf) => {
                match n {
                    Ok(0) | Err(_) => break, // EIO once every writer is gone
                    Ok(n) => ws_tx.send(Message::Binary(proto::encode(proto::DATA, &buf[..n]).into())).await?,
                }
            }
            msg = ws_rx.next(), if status.is_none() => {
                let Some(Ok(msg)) = msg else { client_gone = true; break };
                let Message::Binary(data) = msg else {
                    if matches!(msg, Message::Close(_)) { client_gone = true; break }
                    continue;
                };
                let frames = proto::decode(&data).map_err(anyhow::Error::msg)?;
                let mut shutdown = false;
                for (kind, payload) in frames {
                    match kind {
                        proto::DATA => pty_w.write_all(payload).await?,
                        proto::WINDOW_SIZE => {
                            if let Some((cols, rows)) = proto::window_size(payload) {
                                let _ = pty_w.resize(pty_process::Size::new(rows as u16, cols as u16));
                            }
                        }
                        proto::SHUTDOWN => shutdown = true,
                        _ => {} // heartbeat
                    }
                }
                if shutdown { client_gone = true; break }
            }
            st = child.wait(), if status.is_none() => {
                status = Some(st);
                drain.as_mut().reset(tokio::time::Instant::now() + std::time::Duration::from_millis(500));
            }
            _ = &mut drain, if status.is_some() => break,
        }
    }
    if status.is_none() {
        let _ = child.start_kill();
        status = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait())
            .await
            .ok();
    }
    if command_mode && !client_gone {
        let code = match status {
            Some(Ok(st)) => process::decode_status(st).0,
            _ => -1,
        };
        let _ = ws_tx
            .send(Message::Binary(
                proto::encode(proto::EXIT, &code.to_be_bytes()).into(),
            ))
            .await;
    }
    let _ = ws_tx
        .send(Message::Binary(
            proto::encode(proto::SESSION_CLOSE, &[]).into(),
        ))
        .await;
    let _ = ws_tx.close().await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_command_mode() {
        let q = parse(Some(
            "cmd=echo&args=a+b&args=c&env=X%3D1&shell=%2Fbin%2Fbash&uid=0".into(),
        ))
        .unwrap();
        assert_eq!(q.cmd, "echo");
        assert_eq!(q.args, ["a b", "c"]);
        assert_eq!(q.env, ["X=1"]);
        assert_eq!(q.uid, Some(0));
        let (prog, args, arg0) = command_for(&q, "/bin/bash");
        assert_eq!(prog, "/bin/bash");
        assert_eq!(args, ["-lc", "echo 'a b' c"]);
        assert_eq!(arg0, None);
    }

    #[test]
    fn login_shell_and_direct_command() {
        let q = parse(None).unwrap();
        let (prog, args, arg0) = command_for(&q, "/bin/zsh");
        assert_eq!((prog.as_str(), args.len()), ("/bin/zsh", 0));
        assert_eq!(arg0.as_deref(), Some("-zsh"));
        let q = parse(Some("cmd=top&args=-b".into())).unwrap();
        let (prog, args, _) = command_for(&q, "/bin/bash");
        assert_eq!(prog, "top");
        assert_eq!(args, ["-b"]);
    }
}
