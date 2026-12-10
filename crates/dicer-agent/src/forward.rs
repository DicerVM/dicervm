//! `/v1/forward`: one WebSocket per forwarded connection. The upstream inside the
//! guest comes from `X-Inlets-Upstream` (`host:port` or `unix:/path`).

use crate::error::ApiError;
use axum::{
    extract::ws::{Message, WebSocket, WebSocketUpgrade},
    http::HeaderMap,
    response::Response,
};
use futures::{SinkExt, StreamExt};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};

pub const UPSTREAM_HEADER: &str = "x-inlets-upstream";

/// `GET /v1/forward` (WebSocket upgrade). Dials the upstream before upgrading so
/// a refused connection is reported as an HTTP error.
pub async fn forward(ws: WebSocketUpgrade, headers: HeaderMap) -> Result<Response, ApiError> {
    let upstream = headers
        .get(UPSTREAM_HEADER)
        .and_then(|v| v.to_str().ok())
        .filter(|v| !v.is_empty())
        .ok_or_else(|| ApiError::bad_request("X-Inlets-Upstream header is required"))?
        .to_string();
    let bad_gateway = |e: std::io::Error| {
        ApiError::new(
            axum::http::StatusCode::BAD_GATEWAY,
            format!("dial {upstream}: {e}"),
        )
    };
    if let Some(path) = upstream.strip_prefix("unix:") {
        let conn = tokio::net::UnixStream::connect(path)
            .await
            .map_err(bad_gateway)?;
        Ok(ws.on_upgrade(move |s| pipe(s, conn)))
    } else {
        let conn = tokio::net::TcpStream::connect(&upstream)
            .await
            .map_err(bad_gateway)?;
        let _ = conn.set_nodelay(true);
        Ok(ws.on_upgrade(move |s| pipe(s, conn)))
    }
}

async fn pipe<S: AsyncRead + AsyncWrite + Send + 'static>(socket: WebSocket, conn: S) {
    let (mut r, mut w) = tokio::io::split(conn);
    let (mut ws_tx, mut ws_rx) = socket.split();
    let up = async {
        while let Some(Ok(msg)) = ws_rx.next().await {
            match msg {
                Message::Binary(b) => {
                    if w.write_all(&b).await.is_err() {
                        break;
                    }
                }
                Message::Text(t) => {
                    if w.write_all(t.as_bytes()).await.is_err() {
                        break;
                    }
                }
                Message::Close(_) => break,
                _ => {}
            }
        }
        let _ = w.shutdown().await;
    };
    let down = async {
        let mut buf = vec![0u8; 32 * 1024];
        loop {
            match r.read(&mut buf).await {
                Ok(0) | Err(_) => break,
                Ok(n) => {
                    if ws_tx
                        .send(Message::Binary(buf[..n].to_vec().into()))
                        .await
                        .is_err()
                    {
                        break;
                    }
                }
            }
        }
        let _ = ws_tx.close().await;
    };
    tokio::join!(up, down);
}
