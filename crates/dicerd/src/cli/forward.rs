//! `vm forward`: local listeners tunnelled to a VM, one WebSocket per connection.

use super::client::{Client, seg};
use anyhow::{Context, bail};
use clap::Args;
use futures::{SinkExt, StreamExt};
use std::{path::PathBuf, sync::Arc};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio_tungstenite::tungstenite::Message;

#[derive(Args)]
pub struct ForwardArgs {
    /// VM hostname or name.
    pub host: String,
    /// Forwards without -L, in the same syntax.
    pub specs: Vec<String>,
    /// `[bind:]port:host:port`, `[bind:]port:/remote.sock`,
    /// `/local.sock:/remote.sock` or `host:port` (repeatable).
    #[arg(short = 'L', long = "local")]
    pub local: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Listen {
    Tcp(String, u16),
    Unix(PathBuf),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mapping {
    pub listen: Listen,
    /// `X-Inlets-Upstream`: `host:port` or `unix:/path`.
    pub upstream: String,
}

fn looks_like_path(s: &str) -> bool {
    !s.is_empty()
        && (s.starts_with('/') || s.starts_with("./") || s.starts_with("../") || s.contains('/'))
}

fn port(s: &str, spec: &str) -> anyhow::Result<u16> {
    s.trim()
        .parse()
        .with_context(|| format!("invalid port {s:?} in forward spec {spec:?}"))
}

/// Parse an SSH `-L`-style spec. Without a bind address the listener is on 127.0.0.1.
pub fn parse(spec: &str) -> anyhow::Result<Mapping> {
    let spec = spec.trim();
    let default_bind = "127.0.0.1".to_string();
    if spec.is_empty() {
        bail!("empty forward spec");
    }
    // A local Unix socket: `/local.sock:/remote.sock` or `/local.sock:host:port`.
    if ["/", "./", "../", "~/"].iter().any(|p| spec.starts_with(p)) {
        let (l, r) = spec
            .split_once(':')
            .with_context(|| format!("invalid forward spec {spec:?}"))?;
        let upstream = if looks_like_path(r) {
            format!("unix:{r}")
        } else {
            let (h, p) = r
                .rsplit_once(':')
                .with_context(|| format!("invalid forward spec {spec:?}: want host:port"))?;
            format!("{h}:{}", port(p, spec)?)
        };
        let l = if let Some(rest) = l.strip_prefix("~/") {
            PathBuf::from(std::env::var("HOME").unwrap_or_default()).join(rest)
        } else {
            std::path::absolute(l)?
        };
        return Ok(Mapping {
            listen: Listen::Unix(l),
            upstream,
        });
    }
    if let Some(i) = spec.find(":/") {
        let listen = &spec[..i];
        let sock = &spec[i + 1..];
        let (bind, p) = match listen.rfind(':') {
            None => (default_bind, port(listen, spec)?),
            Some(j) => (listen[..j].to_string(), port(&listen[j + 1..], spec)?),
        };
        return Ok(Mapping {
            listen: Listen::Tcp(bind, p),
            upstream: format!("unix:{sock}"),
        });
    }
    let parts: Vec<&str> = spec.split(':').collect();
    match parts.as_slice() {
        [h, p] => {
            let p = port(p, spec)?;
            Ok(Mapping {
                listen: Listen::Tcp((*h).to_string(), p),
                upstream: format!("{h}:{p}"),
            })
        }
        [lp, h, rp] => Ok(Mapping {
            listen: Listen::Tcp(default_bind, port(lp, spec)?),
            upstream: format!("{h}:{}", port(rp, spec)?),
        }),
        [b, lp, h, rp] => Ok(Mapping {
            listen: Listen::Tcp((*b).to_string(), port(lp, spec)?),
            upstream: format!("{h}:{}", port(rp, spec)?),
        }),
        _ => bail!("invalid forward spec {spec:?}: expected 2-4 colon-separated parts"),
    }
}

enum Listener {
    Tcp(tokio::net::TcpListener),
    Unix(tokio::net::UnixListener, PathBuf),
}

type Conn = Box<dyn super::client::Io>;

impl Listener {
    async fn accept(&self) -> std::io::Result<Conn> {
        Ok(match self {
            Listener::Tcp(l) => {
                let (s, _) = l.accept().await?;
                let _ = s.set_nodelay(true);
                Box::new(s)
            }
            Listener::Unix(l, _) => Box::new(l.accept().await?.0),
        })
    }
}

pub async fn run(c: &Client, a: &ForwardArgs) -> anyhow::Result<i32> {
    let specs: Vec<&String> = a.local.iter().chain(&a.specs).collect();
    if specs.is_empty() {
        bail!("no forwards given; use -L [bind:]port:host:port");
    }
    let mappings = specs
        .iter()
        .map(|s| parse(s))
        .collect::<anyhow::Result<Vec<_>>>()?;
    let host = c.resolve(&a.host).await?;
    let mut listeners = vec![];
    for m in &mappings {
        let l = match &m.listen {
            Listen::Tcp(bind, p) => {
                let l = tokio::net::TcpListener::bind((bind.as_str(), *p))
                    .await
                    .with_context(|| format!("listen on {bind}:{p}"))?;
                println!("Forwarding {} -> {} in {host}", l.local_addr()?, m.upstream);
                Listener::Tcp(l)
            }
            Listen::Unix(path) => {
                if let Ok(md) = std::fs::symlink_metadata(path) {
                    use std::os::unix::fs::FileTypeExt;
                    if md.file_type().is_socket() {
                        let _ = std::fs::remove_file(path);
                    }
                }
                let l = tokio::net::UnixListener::bind(path)
                    .with_context(|| format!("listen on {}", path.display()))?;
                println!("Forwarding {} -> {} in {host}", path.display(), m.upstream);
                Listener::Unix(l, path.clone())
            }
        };
        listeners.push((Arc::new(l), m.upstream.clone()));
    }
    use std::io::Write;
    std::io::stdout().flush()?;

    let client_id = format!("dicer-{:016x}", rand::random::<u64>());
    let mut tasks = vec![];
    for (l, upstream) in &listeners {
        let (l, upstream, c, host, id) = (
            l.clone(),
            upstream.clone(),
            c.clone(),
            host.clone(),
            client_id.clone(),
        );
        tasks.push(tokio::spawn(async move {
            loop {
                let conn = match l.accept().await {
                    Ok(conn) => conn,
                    Err(e) => {
                        tracing::info!("accept: {e}");
                        continue;
                    }
                };
                let (c, host, upstream, id) =
                    (c.clone(), host.clone(), upstream.clone(), id.clone());
                tokio::spawn(async move {
                    if let Err(e) = tunnel(&c, &host, &upstream, &id, conn).await {
                        tracing::info!("forward to {upstream}: {e:#}");
                    }
                });
            }
        }));
    }
    tokio::signal::ctrl_c().await?;
    for t in tasks {
        t.abort();
    }
    for (l, _) in &listeners {
        if let Listener::Unix(_, p) = l.as_ref() {
            let _ = std::fs::remove_file(p);
        }
    }
    Ok(0)
}

async fn tunnel(
    c: &Client,
    host: &str,
    upstream: &str,
    client_id: &str,
    conn: impl AsyncRead + AsyncWrite + Unpin,
) -> anyhow::Result<()> {
    let ws = c
        .websocket(
            &format!("/vm/{}/forward", seg(host)),
            &[
                ("X-Inlets-Upstream", upstream.to_string()),
                ("X-Inlets-Mode", "local".to_string()),
                ("X-Inlets-Client-ID", client_id.to_string()),
            ],
        )
        .await?;
    let (mut sink, mut stream) = ws.split();
    let (mut rd, mut wr) = tokio::io::split(conn);
    let up = async {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            let n = rd.read(&mut buf).await?;
            if n == 0 {
                let _ = sink.send(Message::Close(None)).await;
                return anyhow::Ok(());
            }
            sink.send(Message::Binary(buf[..n].to_vec().into())).await?;
        }
    };
    let down = async {
        while let Some(msg) = stream.next().await {
            match msg {
                Ok(Message::Binary(b)) => wr.write_all(&b).await?,
                Ok(Message::Text(t)) => wr.write_all(t.as_bytes()).await?,
                Ok(Message::Close(_)) | Err(_) => break,
                Ok(_) => {}
            }
        }
        let _ = wr.shutdown().await;
        anyhow::Ok(())
    };
    // The guest side closing ends the tunnel; local EOF only closes our half.
    let up = async {
        up.await?;
        // Keep the down direction running until the guest closes.
        std::future::pending::<anyhow::Result<()>>().await
    };
    tokio::select! {
        r = up => r,
        r = down => r,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tcp(b: &str, p: u16, up: &str) -> Mapping {
        Mapping {
            listen: Listen::Tcp(b.into(), p),
            upstream: up.into(),
        }
    }

    #[test]
    fn specs() {
        assert_eq!(
            parse("8080:127.0.0.1:80").unwrap(),
            tcp("127.0.0.1", 8080, "127.0.0.1:80")
        );
        assert_eq!(
            parse("0.0.0.0:8080:127.0.0.1:80").unwrap(),
            tcp("0.0.0.0", 8080, "127.0.0.1:80")
        );
        assert_eq!(
            parse("127.0.0.1:3000").unwrap(),
            tcp("127.0.0.1", 3000, "127.0.0.1:3000")
        );
        assert_eq!(
            parse("2375:/var/run/docker.sock").unwrap(),
            tcp("127.0.0.1", 2375, "unix:/var/run/docker.sock")
        );
        assert_eq!(
            parse("127.0.0.1:2375:/var/run/docker.sock").unwrap(),
            tcp("127.0.0.1", 2375, "unix:/var/run/docker.sock")
        );
        assert_eq!(
            parse("/tmp/d.sock:/var/run/docker.sock").unwrap(),
            Mapping {
                listen: Listen::Unix("/tmp/d.sock".into()),
                upstream: "unix:/var/run/docker.sock".into()
            }
        );
        assert_eq!(
            parse("/tmp/d.sock:127.0.0.1:80").unwrap(),
            Mapping {
                listen: Listen::Unix("/tmp/d.sock".into()),
                upstream: "127.0.0.1:80".into()
            }
        );
        assert!(parse("a:b:c:d:e").is_err());
        assert!(parse("x:y").is_err());
    }
}
