//! `/v1/shell`: an interactive login shell on a PTY, framed per the SlicerVM
//! shell protocol (`[type:u8][len:u32 BE][payload]`).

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

struct ShellQuery {
    shell: String,
    uid: Option<u32>,
    gid: Option<u32>,
    cwd: String,
}

fn parse(raw: Option<String>) -> Result<ShellQuery, ApiError> {
    let mut q = ShellQuery {
        shell: String::new(),
        uid: None,
        gid: None,
        cwd: String::new(),
    };
    for (k, v) in url_pairs(&raw.unwrap_or_default()) {
        match k.as_str() {
            "shell" => q.shell = v,
            "cwd" => q.cwd = v,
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

async fn session(socket: WebSocket, q: ShellQuery) -> anyhow::Result<()> {
    let who = user::resolve(q.uid, q.gid);
    let shell_path = if q.shell.is_empty() {
        let s = who.shell.to_string_lossy().into_owned();
        if s.is_empty() || s.ends_with("nologin") || s.ends_with("false") {
            "/bin/bash".to_string()
        } else {
            s
        }
    } else {
        q.shell.clone()
    };
    let cwd = if q.cwd.is_empty() {
        who.home.clone()
    } else {
        user::expand_tilde(&q.cwd, &who.home)
    };
    let (pty, pts) = pty_process::open()?;
    pty.resize(pty_process::Size::new(24, 80))?;
    let hook = process::switch_user_hook(&who, false);
    let name = std::path::Path::new(&shell_path)
        .file_name()
        .map(|n| format!("-{}", n.to_string_lossy()));
    let mut cmd = pty_process::Command::new(&shell_path)
        .env_clear()
        .env("PATH", process::DEFAULT_PATH)
        .env("HOME", &who.home)
        .env("USER", &who.name)
        .env("LOGNAME", &who.name)
        .env("SHELL", &shell_path)
        .env("TERM", "xterm-256color")
        .env("LANG", "C.UTF-8")
        .current_dir(if cwd.is_dir() { cwd } else { "/".into() });
    if let Some(n) = name {
        cmd = cmd.arg0(n); // login shell
    }
    // SAFETY: the hook only makes async-signal-safe syscalls.
    let cmd = unsafe { cmd.pre_exec(hook) };
    let mut child = cmd.spawn(pts)?;

    let (mut pty_r, mut pty_w) = pty.into_split();
    let (mut ws_tx, mut ws_rx) = socket.split();
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        tokio::select! {
            n = pty_r.read(&mut buf) => {
                match n {
                    Ok(0) | Err(_) => break, // EIO once the shell exits
                    Ok(n) => ws_tx.send(Message::Binary(proto::encode(proto::DATA, &buf[..n]).into())).await?,
                }
            }
            msg = ws_rx.next() => {
                let Some(Ok(msg)) = msg else { break };
                let Message::Binary(data) = msg else {
                    if matches!(msg, Message::Close(_)) { break }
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
                if shutdown { break }
            }
            _ = child.wait() => break,
        }
    }
    // Drain anything the shell printed before exiting, then hang up.
    let _ = child.start_kill();
    let _ = tokio::time::timeout(std::time::Duration::from_secs(2), child.wait()).await;
    let _ = ws_tx
        .send(Message::Binary(
            proto::encode(proto::SESSION_CLOSE, &[]).into(),
        ))
        .await;
    let _ = ws_tx.close().await;
    Ok(())
}
