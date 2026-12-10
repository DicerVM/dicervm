//! Talking to a VM's guest agent: HTTP/1.1 over the stream from
//! [`Instance::connect_agent`], and WebSocket piping for shell/forward.

use crate::runtime::Instance;
use anyhow::Context;
use axum::{
    body::Body,
    extract::ws::{Message as AxMsg, WebSocket},
    http::{HeaderMap, HeaderValue, Method, Request, Response, header},
};
use futures::{SinkExt, StreamExt};
use hyper_util::rt::TokioIo;
use tokio_tungstenite::tungstenite::{Message as TgMsg, client::IntoClientRequest};

const HOP_BY_HOP: &[&str] = &[
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "host",
    "authorization",
];

/// Send one request to the agent on a fresh connection.
pub async fn send(inst: &dyn Instance, req: Request<Body>) -> anyhow::Result<Response<Body>> {
    let io = inst
        .connect_agent()
        .await
        .context("connect to guest agent")?;
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io)).await?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::debug!("agent connection: {e}");
        }
    });
    let resp = sender.send_request(req).await.context("agent request")?;
    Ok(resp.map(Body::new))
}

/// Forward a client request to `agent_path` (e.g. `/v1/exec`) with the same
/// method, query, body and end-to-end headers. Bodies stream both ways.
pub async fn proxy(
    inst: &dyn Instance,
    method: Method,
    agent_path: &str,
    query: Option<&str>,
    headers: &HeaderMap,
    body: Body,
) -> anyhow::Result<Response<Body>> {
    let uri = match query {
        Some(q) if !q.is_empty() => format!("{agent_path}?{q}"),
        _ => agent_path.to_string(),
    };
    let mut req = Request::builder().method(method).uri(uri).body(body)?;
    for (k, v) in headers {
        if !HOP_BY_HOP.contains(&k.as_str()) {
            req.headers_mut().append(k.clone(), v.clone());
        }
    }
    req.headers_mut()
        .insert(header::HOST, HeaderValue::from_static("agent"));
    let mut resp = send(inst, req).await?;
    for h in ["connection", "keep-alive", "transfer-encoding"] {
        resp.headers_mut().remove(h);
    }
    Ok(resp)
}

/// GET a JSON document from the agent.
pub async fn get_json<T: serde::de::DeserializeOwned>(
    inst: &dyn Instance,
    path: &str,
) -> anyhow::Result<T> {
    let req = Request::get(path)
        .header(header::HOST, "agent")
        .body(Body::empty())?;
    let resp = send(inst, req).await?;
    let status = resp.status();
    let bytes = axum::body::to_bytes(resp.into_body(), 16 << 20).await?;
    if !status.is_success() {
        anyhow::bail!(
            "agent {path}: {status}: {}",
            String::from_utf8_lossy(&bytes)
        );
    }
    Ok(serde_json::from_slice(&bytes)?)
}

/// POST to the agent and ignore the body.
pub async fn post_empty(inst: &dyn Instance, path: &str) -> anyhow::Result<()> {
    let req = Request::post(path)
        .header(header::HOST, "agent")
        .body(Body::empty())?;
    let resp = send(inst, req).await?;
    if !resp.status().is_success() {
        anyhow::bail!("agent {path}: {}", resp.status());
    }
    Ok(())
}

pub type AgentWs = tokio_tungstenite::WebSocketStream<crate::runtime::AgentIo>;

/// Open a WebSocket to the agent. Returns the agent's HTTP error response
/// (as `Err(Ok(resp))`) if it refused the upgrade.
pub async fn connect_ws(
    inst: &dyn Instance,
    path_and_query: &str,
    extra_headers: &HeaderMap,
) -> Result<AgentWs, Result<Response<Body>, anyhow::Error>> {
    let io = inst.connect_agent().await.map_err(Err)?;
    let mut req = format!("ws://agent{path_and_query}")
        .into_client_request()
        .map_err(|e| Err(e.into()))?;
    for (k, v) in extra_headers {
        let name = k.as_str();
        if name.starts_with("x-") {
            req.headers_mut().insert(k.clone(), v.clone());
        }
    }
    match tokio_tungstenite::client_async(req, io).await {
        Ok((ws, _)) => Ok(ws),
        Err(tokio_tungstenite::tungstenite::Error::Http(resp)) => {
            let (parts, body) = resp.into_parts();
            Err(Ok(Response::from_parts(
                parts,
                Body::from(body.unwrap_or_default()),
            )))
        }
        Err(e) => Err(Err(e.into())),
    }
}

/// Pipe messages between the client and the agent until either side closes.
pub async fn pipe_ws(client: WebSocket, agent: AgentWs) {
    let (mut c_tx, mut c_rx) = client.split();
    let (mut a_tx, mut a_rx) = agent.split();
    let up = async {
        while let Some(Ok(m)) = c_rx.next().await {
            let m = match m {
                AxMsg::Binary(b) => TgMsg::Binary(b),
                AxMsg::Text(t) => TgMsg::Text(t.as_str().into()),
                AxMsg::Ping(p) => TgMsg::Ping(p),
                AxMsg::Pong(p) => TgMsg::Pong(p),
                AxMsg::Close(_) => break,
            };
            if a_tx.send(m).await.is_err() {
                break;
            }
        }
        let _ = a_tx.close().await;
    };
    let down = async {
        while let Some(Ok(m)) = a_rx.next().await {
            let m = match m {
                TgMsg::Binary(b) => AxMsg::Binary(b),
                TgMsg::Text(t) => AxMsg::Text(t.as_str().into()),
                TgMsg::Ping(p) => AxMsg::Ping(p),
                TgMsg::Pong(p) => AxMsg::Pong(p),
                TgMsg::Close(_) => break,
                TgMsg::Frame(_) => continue,
            };
            if c_tx.send(m).await.is_err() {
                break;
            }
        }
        let _ = c_tx.close().await;
    };
    tokio::select! {
        _ = up => {},
        _ = down => {},
    }
}
