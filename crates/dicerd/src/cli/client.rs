//! HTTP and WebSocket access to the daemon's REST API, over TCP or a Unix socket.

use anyhow::{Context, anyhow, bail};
use dicer_types::{ErrorBody, node::Node};
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::{Serialize, de::DeserializeOwned};
use std::path::PathBuf;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{client::IntoClientRequest, http::HeaderValue},
};

/// Default API address, as for `dicer up`.
pub const DEFAULT_URL: &str = "http://127.0.0.1:8080";
/// Token file written by the daemon on first start.
pub const DEFAULT_TOKEN_FILE: &str = "/var/lib/dicer/auth/token";

/// Connection flags shared by every client command.
#[derive(clap::Args, Debug, Clone, Default)]
pub struct ConnArgs {
    /// API URL, or a Unix socket path (`/path.sock`, `unix:///path`).
    /// Env: DICER_URL, then SLICER_URL. Default http://127.0.0.1:8080.
    #[arg(long, global = true, alias = "api", value_name = "URL")]
    pub url: Option<String>,
    /// API token. Env: DICER_TOKEN, then SLICER_TOKEN.
    #[arg(long, global = true, value_name = "TOKEN")]
    pub token: Option<String>,
    /// File holding the API token. Env: DICER_TOKEN_FILE, then SLICER_TOKEN_FILE.
    /// Without any token, /var/lib/dicer/auth/token is read if readable.
    #[arg(long, global = true, value_name = "PATH")]
    pub token_file: Option<PathBuf>,
}

fn env(names: &[&str]) -> Option<String> {
    names
        .iter()
        .filter_map(|n| std::env::var(n).ok())
        .find(|v| !v.trim().is_empty())
}

fn expand_home(p: &str) -> PathBuf {
    if let Some(rest) = p.strip_prefix("~/")
        && let Some(home) = std::env::var_os("HOME")
    {
        return PathBuf::from(home).join(rest);
    }
    PathBuf::from(p)
}

fn read_token(path: &std::path::Path) -> anyhow::Result<String> {
    let t = std::fs::read_to_string(path)
        .with_context(|| format!("read token file {}", path.display()))?;
    Ok(t.trim().to_string())
}

/// Recognise a Unix socket API address the way the Go SDK does.
pub fn unix_socket_path(url: &str) -> Option<PathBuf> {
    let url = url.trim();
    let explicit = url.starts_with("unix://");
    let path = url.strip_prefix("unix://").unwrap_or(url);
    if !explicit && path.contains("://") {
        return None;
    }
    if path.starts_with('/')
        || path.starts_with("./")
        || path.starts_with("../")
        || path.starts_with("~/")
        || path.ends_with(".sock")
        || (explicit && !path.is_empty())
    {
        return Some(expand_home(path));
    }
    None
}

/// Anything a WebSocket can run over.
pub trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

pub type Ws = WebSocketStream<Box<dyn Io>>;

#[derive(Clone)]
pub struct Client {
    http: reqwest::Client,
    /// Scheme and authority used to build request URLs (`http://unix` for sockets).
    base: String,
    unix: Option<PathBuf>,
    /// `host:port` for WebSocket dials over TCP.
    authority: String,
    token: Option<String>,
}

/// Percent-encode one path segment.
pub fn seg(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{b:02X}"));
        }
    }
    out
}

/// Build a query string from ordered pairs.
pub fn query<'a>(pairs: impl IntoIterator<Item = (&'a str, &'a str)>) -> String {
    let mut s = form_urlencoded::Serializer::new(String::new());
    for (k, v) in pairs {
        s.append_pair(k, v);
    }
    let q = s.finish();
    if q.is_empty() { q } else { format!("?{q}") }
}

impl Client {
    pub fn from_args(args: &ConnArgs) -> anyhow::Result<Self> {
        let url = args
            .url
            .clone()
            .or_else(|| env(&["DICER_URL", "SLICER_URL"]))
            .unwrap_or_else(|| DEFAULT_URL.to_string());
        let token = if let Some(t) = &args.token {
            Some(t.trim().to_string())
        } else if let Some(f) = &args.token_file {
            Some(read_token(&expand_home(&f.to_string_lossy()))?)
        } else if let Some(t) = env(&["DICER_TOKEN"]) {
            Some(t.trim().to_string())
        } else if let Some(f) = env(&["DICER_TOKEN_FILE"]) {
            Some(read_token(&expand_home(&f))?)
        } else if let Some(t) = env(&["SLICER_TOKEN"]) {
            Some(t.trim().to_string())
        } else if let Some(f) = env(&["SLICER_TOKEN_FILE"]) {
            Some(read_token(&expand_home(&f))?)
        } else {
            std::fs::read_to_string(DEFAULT_TOKEN_FILE)
                .ok()
                .map(|t| t.trim().to_string())
        }
        .filter(|t| !t.is_empty());
        Self::new(&url, token)
    }

    pub fn new(url: &str, token: Option<String>) -> anyhow::Result<Self> {
        let builder = reqwest::Client::builder();
        if let Some(path) = unix_socket_path(url) {
            let http = builder.unix_socket(path.clone()).build()?;
            return Ok(Self {
                http,
                base: "http://localhost".into(),
                unix: Some(path),
                authority: "localhost".into(),
                token,
            });
        }
        let parsed = reqwest::Url::parse(url).with_context(|| format!("invalid API URL {url}"))?;
        match parsed.scheme() {
            "http" => {}
            "https" => {
                bail!("https API URLs are not supported by this build; use http or a Unix socket")
            }
            s => bail!("unsupported URL scheme {s:?}"),
        }
        let host = parsed
            .host_str()
            .ok_or_else(|| anyhow!("API URL {url} has no host"))?;
        let port = parsed.port_or_known_default().unwrap_or(80);
        let authority = if host.contains(':') {
            format!("[{host}]:{port}")
        } else {
            format!("{host}:{port}")
        };
        Ok(Self {
            http: builder.build()?,
            base: format!("http://{authority}"),
            unix: None,
            authority,
            token,
        })
    }

    /// Environment that points another `dicer` process at the same API.
    pub fn child_env(&self) -> Vec<(String, String)> {
        let url = match &self.unix {
            Some(p) => p.display().to_string(),
            None => self.base.clone(),
        };
        let mut v = vec![("DICER_URL".to_string(), url)];
        if let Some(t) = &self.token {
            v.push(("DICER_TOKEN".to_string(), t.clone()));
        }
        v
    }

    pub fn request(&self, method: Method, path_and_query: &str) -> RequestBuilder {
        let rb = self
            .http
            .request(method, format!("{}{}", self.base, path_and_query));
        match &self.token {
            Some(t) => rb.bearer_auth(t),
            None => rb,
        }
    }

    /// Send a request; non-2xx statuses become errors carrying the server's message.
    pub async fn send(&self, rb: RequestBuilder) -> anyhow::Result<Response> {
        let res = rb.send().await.map_err(|e| self.connect_error(e))?;
        check(res).await
    }

    fn connect_error(&self, e: reqwest::Error) -> anyhow::Error {
        let target = match &self.unix {
            Some(p) => p.display().to_string(),
            None => self.base.clone(),
        };
        if e.is_connect() {
            anyhow!("cannot connect to the DicerVM API at {target}: {e}")
        } else {
            anyhow!("request to {target} failed: {e}")
        }
    }

    pub async fn get<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        let res = self.send(self.request(Method::GET, path)).await?;
        json(res).await
    }

    pub async fn post<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: Option<&B>,
    ) -> anyhow::Result<T> {
        let mut rb = self.request(Method::POST, path);
        if let Some(b) = body {
            rb = rb.json(b);
        }
        json(self.send(rb).await?).await
    }

    /// POST and return the response body as text (for plain-text acknowledgements).
    pub async fn post_text(&self, path: &str) -> anyhow::Result<String> {
        let res = self.send(self.request(Method::POST, path)).await?;
        Ok(res.text().await?)
    }

    pub async fn patch<B: Serialize, T: DeserializeOwned>(
        &self,
        path: &str,
        body: &B,
    ) -> anyhow::Result<T> {
        json(
            self.send(self.request(Method::PATCH, path).json(body))
                .await?,
        )
        .await
    }

    pub async fn delete<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        json(self.send(self.request(Method::DELETE, path)).await?).await
    }

    /// All VMs, optionally filtered by an exact tag.
    pub async fn nodes(&self, tag: Option<&str>) -> anyhow::Result<Vec<Node>> {
        let q = query(tag.map(|t| ("tag", t)));
        self.get(&format!("/nodes{q}")).await
    }

    /// Resolve a hostname or friendly name (the `name=<x>` tag) to a node.
    pub async fn resolve_node(&self, reference: &str) -> anyhow::Result<Node> {
        let nodes = self.nodes(None).await?;
        if let Some(n) = nodes.iter().find(|n| n.hostname == reference) {
            return Ok(n.clone());
        }
        let tag = format!("name={reference}");
        let mut matches: Vec<&Node> = nodes.iter().filter(|n| n.tags.contains(&tag)).collect();
        match matches.len() {
            0 => bail!("VM {reference} not found"),
            1 => Ok(matches.remove(0).clone()),
            _ => bail!(
                "name {reference} matches several VMs: {}",
                matches
                    .iter()
                    .map(|n| n.hostname.as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        }
    }

    /// Resolve a hostname or friendly name to the canonical hostname.
    pub async fn resolve(&self, reference: &str) -> anyhow::Result<String> {
        Ok(self.resolve_node(reference).await?.hostname)
    }

    /// Open a WebSocket to `path_and_query` with extra request headers.
    pub async fn websocket(
        &self,
        path_and_query: &str,
        headers: &[(&str, String)],
    ) -> anyhow::Result<Ws> {
        let url = format!("ws://{}{}", self.authority, path_and_query);
        let mut req = url.into_client_request()?;
        if let Some(t) = &self.token {
            req.headers_mut().insert(
                "authorization",
                HeaderValue::from_str(&format!("Bearer {t}"))?,
            );
        }
        for (k, v) in headers {
            req.headers_mut().insert(
                tokio_tungstenite::tungstenite::http::HeaderName::from_bytes(k.as_bytes())?,
                HeaderValue::from_str(v)?,
            );
        }
        let stream: Box<dyn Io> = match &self.unix {
            Some(p) => Box::new(
                tokio::net::UnixStream::connect(p)
                    .await
                    .with_context(|| format!("connect {}", p.display()))?,
            ),
            None => Box::new(
                tokio::net::TcpStream::connect(&self.authority)
                    .await
                    .with_context(|| format!("connect {}", self.authority))?,
            ),
        };
        match tokio_tungstenite::client_async(req, stream).await {
            Ok((ws, _)) => Ok(ws),
            Err(tokio_tungstenite::tungstenite::Error::Http(res)) => {
                let status = res.status();
                let body = res.body().as_deref().map(error_message).unwrap_or_default();
                bail!("{status}: {body}")
            }
            Err(e) => Err(e.into()),
        }
    }
}

/// Extract the message from an `{"error": "..."}` body, or return the text.
pub fn error_message(body: &[u8]) -> String {
    match serde_json::from_slice::<ErrorBody>(body) {
        Ok(e) if !e.error.is_empty() => e.error,
        _ => String::from_utf8_lossy(body).trim().to_string(),
    }
}

/// An API error with its status code, so callers can branch on it.
#[derive(Debug)]
pub struct ApiError {
    pub status: StatusCode,
    pub message: String,
}

impl std::fmt::Display for ApiError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        if self.message.is_empty() {
            write!(f, "{}", self.status)
        } else {
            write!(f, "{} ({})", self.message, self.status)
        }
    }
}

impl std::error::Error for ApiError {}

pub async fn check(res: Response) -> anyhow::Result<Response> {
    if res.status().is_success() {
        return Ok(res);
    }
    let status = res.status();
    let body = res.bytes().await.unwrap_or_default();
    Err(ApiError {
        status,
        message: error_message(&body),
    }
    .into())
}

/// Status code of an [`ApiError`] inside an anyhow error, if any.
pub fn status_of(e: &anyhow::Error) -> Option<StatusCode> {
    e.downcast_ref::<ApiError>().map(|e| e.status)
}

pub async fn json<T: DeserializeOwned>(res: Response) -> anyhow::Result<T> {
    let body = res.bytes().await?;
    serde_json::from_slice(&body).with_context(|| {
        format!(
            "unexpected response from the API: {}",
            String::from_utf8_lossy(&body[..body.len().min(200)])
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unix_paths() {
        assert_eq!(
            unix_socket_path("/run/dicer.sock"),
            Some(PathBuf::from("/run/dicer.sock"))
        );
        assert_eq!(
            unix_socket_path("unix:///tmp/x"),
            Some(PathBuf::from("/tmp/x"))
        );
        assert_eq!(unix_socket_path("http://127.0.0.1:8080"), None);
        assert_eq!(
            unix_socket_path("api.sock"),
            Some(PathBuf::from("api.sock"))
        );
    }

    #[test]
    fn segments_and_queries() {
        assert_eq!(seg("a b/c"), "a%20b%2Fc");
        assert_eq!(query([("tag", "name=x")]), "?tag=name%3Dx");
        assert_eq!(query(std::iter::empty()), "");
    }
}
