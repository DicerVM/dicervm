//! `vm shell`: an interactive terminal over the shell WebSocket.

use super::client::{Client, query, seg};
use clap::Args;
use dicer_types::shell::{DATA, HEARTBEAT, SESSION_CLOSE, SHUTDOWN, WINDOW_SIZE, decode, encode};
use futures::{SinkExt, StreamExt};
use std::io::{IsTerminal, Write};
use tokio::io::AsyncReadExt;
use tokio_tungstenite::tungstenite::Message;

/// Ctrl+] ends the session, as in telnet.
const ESCAPE: u8 = 0x1d;

#[derive(Args)]
pub struct ShellArgs {
    /// VM hostname or name.
    pub host: String,
    /// Log in as this uid (default: the guest's non-root user).
    #[arg(long)]
    pub uid: Option<u32>,
    /// Log in with this gid.
    #[arg(long)]
    pub gid: Option<u32>,
    /// Starting directory.
    #[arg(long)]
    pub cwd: Option<String>,
    /// Shell to run (default: the user's login shell).
    #[arg(long)]
    pub shell: Option<String>,
}

/// Restores the terminal when dropped.
struct RawMode;

impl RawMode {
    fn enable() -> Option<Self> {
        crossterm::terminal::enable_raw_mode().ok().map(|_| RawMode)
    }
}

impl Drop for RawMode {
    fn drop(&mut self) {
        let _ = crossterm::terminal::disable_raw_mode();
    }
}

fn window_size() -> Vec<u8> {
    let (cols, rows) = crossterm::terminal::size().unwrap_or((80, 24));
    let mut p = Vec::with_capacity(8);
    p.extend_from_slice(&(cols as u32).to_be_bytes());
    p.extend_from_slice(&(rows as u32).to_be_bytes());
    encode(WINDOW_SIZE, &p)
}

pub async fn run(c: &Client, a: &ShellArgs) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let uid = a.uid.map(|u| u.to_string());
    let gid = a.gid.map(|g| g.to_string());
    let mut q: Vec<(&str, &str)> = vec![];
    if let Some(s) = &a.shell {
        q.push(("shell", s));
    }
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    if let Some(g) = &gid {
        q.push(("gid", g));
    }
    if let Some(cwd) = &a.cwd {
        q.push(("cwd", cwd));
    }
    let tty = std::io::stdin().is_terminal();
    eprintln!("Connecting to VM: {host}");
    let mut ws = c
        .websocket(&format!("/vm/{}/shell{}", seg(&host), query(q)), &[])
        .await?;
    if tty {
        eprintln!("Connected! Press Ctrl+] to exit.");
    }
    let raw = if tty { RawMode::enable() } else { None };

    ws.send(Message::Binary(window_size().into())).await?;
    let mut winch = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?;
    let mut heartbeat = tokio::time::interval(std::time::Duration::from_secs(30));
    heartbeat.tick().await;
    let mut stdin = tokio::io::stdin();
    let mut buf = vec![0u8; 8192];
    let mut stdin_open = true;
    let mut out = std::io::stdout();

    let result: anyhow::Result<()> = async {
        loop {
            tokio::select! {
                msg = ws.next() => {
                    let Some(msg) = msg else { break };
                    match msg? {
                        Message::Binary(b) => {
                            let frames = decode(&b).map_err(anyhow::Error::msg)?;
                            for (kind, payload) in frames {
                                match kind {
                                    DATA => {
                                        out.write_all(payload)?;
                                        out.flush()?;
                                    }
                                    SESSION_CLOSE => return Ok(()),
                                    _ => {}
                                }
                            }
                        }
                        Message::Close(_) => break,
                        _ => {}
                    }
                }
                n = stdin.read(&mut buf), if stdin_open => {
                    let n = n?;
                    if n == 0 {
                        stdin_open = false;
                        if !tty {
                            // End of piped input: send EOT so the remote shell exits.
                            ws.send(Message::Binary(encode(DATA, &[0x04]).into())).await?;
                        }
                        continue;
                    }
                    let data = &buf[..n];
                    if tty && let Some(pos) = data.iter().position(|&b| b == ESCAPE) {
                        if pos > 0 {
                            ws.send(Message::Binary(encode(DATA, &data[..pos]).into())).await?;
                        }
                        ws.send(Message::Binary(encode(SHUTDOWN, &[]).into())).await?;
                        let _ = ws.close(None).await;
                        return Ok(());
                    }
                    ws.send(Message::Binary(encode(DATA, data).into())).await?;
                }
                _ = winch.recv() => {
                    ws.send(Message::Binary(window_size().into())).await?;
                }
                _ = heartbeat.tick() => {
                    ws.send(Message::Binary(encode(HEARTBEAT, &[]).into())).await?;
                }
            }
        }
        Ok(())
    }
    .await;
    drop(raw);
    if tty {
        eprintln!("\r\nConnection closed.");
    }
    result?;
    Ok(0)
}
