//! The data plane: HTTP proxy protocol on a plain and a TLS listener,
//! CONNECT handling (passthrough splice or TLS interception), per-request
//! rule checks and credential injection.

use crate::{
    Mode,
    egress::{Egress, EgressError},
    rules::{self, normalize_host},
    secret::{Injection, RequestInfo},
    state::Store,
    tls::{self, LeafCache},
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, combinators::UnsyncBoxBody};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode, Version,
    body::Incoming,
    header::{self, HeaderName, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_rustls::HttpsConnector;
use hyper_util::{
    client::legacy::Client,
    rt::{TokioExecutor, TokioIo},
};
use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::{
    io::{AsyncRead, AsyncWrite},
    net::TcpListener,
};
use tokio_rustls::{LazyConfigAcceptor, TlsAcceptor};
use tokio_util::sync::CancellationToken;
use tracing::{debug, info};

pub type Body = UnsyncBoxBody<Bytes, hyper::Error>;
type Upstream = Client<HttpsConnector<Egress>, Body>;

const TLS_HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(15);

/// A connection stage: logged at info level with `trace`, else at debug.
macro_rules! stage {
    ($trace:expr, $($arg:tt)+) => {
        if $trace {
            tracing::info!($($arg)+)
        } else {
            tracing::debug!($($arg)+)
        }
    };
}

pub struct Shared {
    pub store: Arc<Store>,
    pub mode: Mode,
    pub egress: Egress,
    pub leaves: LeafCache,
    /// Log each connection stage at info level.
    pub trace: bool,
    upstream: Upstream,
}

impl Shared {
    pub fn new(
        store: Arc<Store>,
        mode: Mode,
        egress: Egress,
        leaves: LeafCache,
        client_tls: rustls::ClientConfig,
        trace: bool,
    ) -> Self {
        let conn = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(client_tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(egress.clone());
        let upstream = Client::builder(TokioExecutor::new())
            .pool_idle_timeout(Duration::from_secs(60))
            .build(conn);
        Self {
            store,
            mode,
            egress,
            leaves,
            trace,
            upstream,
        }
    }
}

fn full(status: StatusCode, msg: &str) -> Response<Body> {
    let mut r = Response::new(
        Full::new(Bytes::from(format!("{msg}\n")))
            .map_err(|never| match never {})
            .boxed_unsync(),
    );
    *r.status_mut() = status;
    r.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("text/plain; charset=utf-8"),
    );
    r
}

fn empty_ok() -> Response<Body> {
    Response::new(
        http_body_util::Empty::new()
            .map_err(|never| match never {})
            .boxed_unsync(),
    )
}

fn proxy_auth_required() -> Response<Body> {
    let mut r = full(
        StatusCode::PROXY_AUTHENTICATION_REQUIRED,
        "proxy authentication required",
    );
    r.headers_mut().insert(
        header::PROXY_AUTHENTICATE,
        HeaderValue::from_static("Basic realm=\"dicer-proxy\""),
    );
    r
}

/// The token from `Proxy-Authorization: Basic base64(user:token)` (any
/// user name) or `Bearer token`.
fn proxy_token(h: &HeaderMap) -> Option<String> {
    let v = h.get(header::PROXY_AUTHORIZATION)?.to_str().ok()?.trim();
    let (scheme, rest) = v.split_once(' ')?;
    if scheme.eq_ignore_ascii_case("basic") {
        let dec = B64.decode(rest.trim()).ok()?;
        let s = String::from_utf8(dec).ok()?;
        let (_, tok) = s.split_once(':')?;
        (!tok.is_empty()).then(|| tok.to_string())
    } else if scheme.eq_ignore_ascii_case("bearer") {
        Some(rest.trim().to_string())
    } else {
        None
    }
}

/// One line of the access log.
struct Line<'a> {
    client: &'a str,
    method: &'a str,
    scheme: &'a str,
    host: &'a str,
    port: u16,
    path: Option<&'a str>,
}

impl Line<'_> {
    fn fields(&self) -> String {
        let mut s = format!(
            "client={} method={} scheme={} host={} port={}",
            self.client, self.method, self.scheme, self.host, self.port
        );
        if let Some(p) = self.path {
            s.push_str(&format!(" path={p}"));
        }
        s
    }

    fn deny(&self, mode: Mode, reason: &str) {
        info!(
            "deny {} mode={} reason={reason}",
            self.fields(),
            mode.as_str()
        );
    }
}

/// Accepts plain connections until `stop`.
pub async fn serve_plain(sh: Arc<Shared>, l: TcpListener, stop: CancellationToken) {
    loop {
        let (s, peer) = tokio::select! {
            _ = stop.cancelled() => return,
            r = l.accept() => match r {
                Ok(x) => x,
                Err(e) => { tracing::warn!("accept: {e}"); tokio::time::sleep(Duration::from_millis(100)).await; continue; }
            },
        };
        stage!(sh.trace, %peer, listener = "http", "connection accepted");
        let _ = s.set_nodelay(true);
        tokio::spawn(serve_conn(sh.clone(), s, peer));
    }
}

/// Accepts TLS connections until `stop`.
pub async fn serve_tls(
    sh: Arc<Shared>,
    l: TcpListener,
    acceptor: TlsAcceptor,
    stop: CancellationToken,
) {
    loop {
        let (s, peer) = tokio::select! {
            _ = stop.cancelled() => return,
            r = l.accept() => match r {
                Ok(x) => x,
                Err(e) => { tracing::warn!("accept: {e}"); tokio::time::sleep(Duration::from_millis(100)).await; continue; }
            },
        };
        stage!(sh.trace, %peer, listener = "https", "connection accepted");
        let _ = s.set_nodelay(true);
        let (sh, acceptor) = (sh.clone(), acceptor.clone());
        tokio::spawn(async move {
            match tokio::time::timeout(TLS_HANDSHAKE_TIMEOUT, acceptor.accept(s)).await {
                Ok(Ok(tls)) => {
                    stage!(sh.trace, %peer, "proxy TLS handshake ok");
                    serve_conn(sh, tls, peer).await
                }
                Ok(Err(e)) => info!("proxy TLS handshake from {peer} failed: {e}"),
                Err(_) => info!("proxy TLS handshake from {peer} timed out"),
            }
        });
    }
}

async fn serve_conn<I>(sh: Arc<Shared>, io: I, peer: SocketAddr)
where
    I: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let svc = service_fn(move |req| {
        let sh = sh.clone();
        async move { Ok::<_, Infallible>(handle(sh, peer, req).await) }
    });
    if let Err(e) = http1::Builder::new()
        .serve_connection(TokioIo::new(io), svc)
        .with_upgrades()
        .await
    {
        debug!(%peer, "connection ended: {e}");
    }
}

async fn handle(sh: Arc<Shared>, peer: SocketAddr, req: Request<Incoming>) -> Response<Body> {
    stage!(sh.trace, %peer, method = %req.method(), uri = %req.uri(), "request received");
    let client = match proxy_token(req.headers()).and_then(|t| sh.store.authenticate(&t)) {
        Some(c) => c,
        None => {
            info!(
                "deny peer={peer} method={} target={} reason=proxy-auth",
                req.method(),
                req.uri()
            );
            return proxy_auth_required();
        }
    };
    stage!(sh.trace, %peer, client, "authenticated");
    if req.method() == Method::CONNECT {
        connect(sh, client, req).await
    } else {
        plain(sh, client, req).await
    }
}

async fn connect(sh: Arc<Shared>, client: String, req: Request<Incoming>) -> Response<Body> {
    let Some(auth) = req.uri().authority().cloned() else {
        return full(StatusCode::BAD_REQUEST, "CONNECT needs host:port");
    };
    let host = normalize_host(auth.host());
    let Some(port) = auth.port_u16() else {
        return full(StatusCode::BAD_REQUEST, "CONNECT needs host:port");
    };
    let line = Line {
        client: &client,
        method: "CONNECT",
        scheme: "https",
        host: &host,
        port,
        path: None,
    };
    let Some(m) = sh.store.find(&client, &host, port, None) else {
        if sh.mode == Mode::Strict {
            line.deny(Mode::Strict, "no-rule");
            return full(StatusCode::FORBIDDEN, "no rule allows this destination");
        }
        debug!(client, host, port, "no rule; auditing the first request");
        tokio::spawn(mitm(sh, client, host, port, true, req));
        return empty_ok();
    };
    stage!(sh.trace, client, host, port, rule = %m.rule.host, passthrough = m.rule.passthrough, "rule matched");
    let addrs = match sh.egress.resolve(&host, port).await {
        Ok(a) => a,
        Err(e) => return egress_denied(&line, sh.mode, &e),
    };
    stage!(sh.trace, client, host, port, "egress check passed");
    if m.rule.passthrough {
        let up = match sh.egress.connect_addrs(&host, &addrs).await {
            Ok(s) => s,
            Err(e) => return egress_denied(&line, sh.mode, &e),
        };
        tokio::spawn(splice(sh.trace, client, host, port, up, req));
        return empty_ok();
    }
    tokio::spawn(mitm(sh, client, host, port, false, req));
    empty_ok()
}

fn egress_denied(line: &Line<'_>, mode: Mode, e: &EgressError) -> Response<Body> {
    line.deny(mode, e.reason());
    debug!("{e}");
    match e {
        EgressError::Denied { .. } => full(StatusCode::FORBIDDEN, "destination is denied"),
        _ => full(StatusCode::BAD_GATEWAY, &e.to_string()),
    }
}

async fn splice(
    trace: bool,
    client: String,
    host: String,
    port: u16,
    mut up: tokio::net::TcpStream,
    req: Request<Incoming>,
) {
    let started = Instant::now();
    let upgraded = match hyper::upgrade::on(req).await {
        Ok(u) => u,
        Err(e) => {
            debug!("upgrade failed: {e}");
            return;
        }
    };
    stage!(trace, client, host, port, "hijacked connection");
    stage!(trace, client, host, port, "wrote CONNECT 200");
    let mut down = TokioIo::new(upgraded);
    let (sent, received) = tokio::io::copy_bidirectional(&mut down, &mut up)
        .await
        .unwrap_or((0, 0));
    info!(
        "allow client={client} method=CONNECT scheme=tcp host={host} port={port} passthrough=true bytes_up={sent} bytes_down={received} duration={:.3}s",
        started.elapsed().as_secs_f64()
    );
}

/// Terminates the client's TLS with a leaf for the host and serves the
/// inner HTTP/1.1 requests. With `audit`, the first request is logged and
/// refused and nothing is sent upstream.
async fn mitm(
    sh: Arc<Shared>,
    client: String,
    host: String,
    port: u16,
    audit: bool,
    req: Request<Incoming>,
) {
    let upgraded = match hyper::upgrade::on(req).await {
        Ok(u) => u,
        Err(e) => {
            debug!("upgrade failed: {e}");
            return;
        }
    };
    stage!(sh.trace, client, host, port, "hijacked connection");
    stage!(sh.trace, client, host, port, "wrote CONNECT 200");
    let start = match tokio::time::timeout(
        TLS_HANDSHAKE_TIMEOUT,
        LazyConfigAcceptor::new(rustls::server::Acceptor::default(), TokioIo::new(upgraded)),
    )
    .await
    {
        Ok(Ok(s)) => s,
        Ok(Err(e)) => {
            info!("tls-fail client={client} host={host} port={port} error=\"{e}\" (not TLS?)");
            return;
        }
        Err(_) => {
            info!("tls-fail client={client} host={host} port={port} error=\"timed out\"");
            return;
        }
    };
    let hello = start.client_hello();
    let sni = hello
        .server_name()
        .map(|s| s.to_ascii_lowercase())
        .filter(|s| tls::valid_server_name(s));
    let h1 = hello
        .alpn()
        .map(|mut a| a.any(|p| p == b"http/1.1"))
        .unwrap_or(false);
    let name = sni.unwrap_or_else(|| host.clone());
    let cfg = match sh
        .leaves
        .get(&name)
        .and_then(|ck| tls::server_config(ck, h1))
    {
        Ok(c) => c,
        Err(e) => {
            info!("tls-fail client={client} host={host} port={port} error=\"issue leaf: {e:#}\"");
            return;
        }
    };
    stage!(
        sh.trace,
        client,
        host,
        port,
        leaf = name,
        "issued MITM leaf"
    );
    let tls = match tokio::time::timeout(TLS_HANDSHAKE_TIMEOUT, start.into_stream(cfg)).await {
        Ok(Ok(t)) => t,
        Ok(Err(e)) => {
            info!(
                "tls-fail client={client} host={host} port={port} error=\"{e}\" (does the client trust the host group CA?)"
            );
            return;
        }
        Err(_) => {
            info!("tls-fail client={client} host={host} port={port} error=\"timed out\"");
            return;
        }
    };
    stage!(sh.trace, client, host, port, "inner TLS handshake ok");
    stage!(sh.trace, client, host, port, "entering MITM tunnel");
    let svc = service_fn(move |req: Request<Incoming>| {
        let (sh, client, host) = (sh.clone(), client.clone(), host.clone());
        async move {
            if audit {
                let line = Line {
                    client: &client,
                    method: req.method().as_str(),
                    scheme: "https",
                    host: &host,
                    port,
                    path: Some(req.uri().path()),
                };
                line.deny(Mode::Audit, "no-rule");
                let mut r = full(StatusCode::FORBIDDEN, "no rule allows this destination");
                r.headers_mut()
                    .insert(header::CONNECTION, HeaderValue::from_static("close"));
                return Ok::<_, Infallible>(r);
            }
            Ok(forward(&sh, &client, "https", &host, port, req).await)
        }
    });
    if let Err(e) = http1::Builder::new()
        .serve_connection(TokioIo::new(tls), svc)
        .with_upgrades()
        .await
    {
        debug!("MITM connection ended: {e}");
    }
}

/// A non-CONNECT request on a proxy listener: absolute-form `http://` only.
async fn plain(sh: Arc<Shared>, client: String, req: Request<Incoming>) -> Response<Body> {
    let uri = req.uri();
    match uri.scheme_str() {
        Some("http") => {}
        Some(_) => {
            return full(
                StatusCode::BAD_REQUEST,
                "only http:// URLs can be proxied without CONNECT",
            );
        }
        None => {
            return full(
                StatusCode::BAD_REQUEST,
                "this is a proxy: send absolute-form requests or CONNECT",
            );
        }
    }
    let Some(h) = uri.host() else {
        return full(StatusCode::BAD_REQUEST, "missing host");
    };
    let host = normalize_host(h);
    let port = uri.port_u16().unwrap_or(80);
    forward(&sh, &client, "http", &host, port, req).await
}

/// Checks a request against the client's rules and sends it upstream.
async fn forward(
    sh: &Shared,
    client: &str,
    scheme: &str,
    host: &str,
    port: u16,
    mut req: Request<Incoming>,
) -> Response<Body> {
    let method = req.method().as_str().to_string();
    let path = req.uri().path().to_string();
    // A WebSocket handshake: checked and injected like any request, then the
    // two upgraded connections are spliced (the frames are not inspected).
    let websocket = is_websocket_upgrade(&req);
    let client_upgrade = websocket.then(|| hyper::upgrade::on(&mut req));
    let line = Line {
        client,
        method: &method,
        scheme,
        host,
        port,
        path: Some(&path),
    };
    if rules::has_dot_segments(&path) {
        line.deny(sh.mode, "bad-path");
        return full(StatusCode::FORBIDDEN, "path has dot segments");
    }
    let Some(m) = sh.store.find(client, host, port, Some((&method, &path))) else {
        line.deny(sh.mode, "no-rule");
        return full(StatusCode::FORBIDDEN, "no rule allows this request");
    };

    let (mut parts, body) = req.into_parts();
    let pq = parts
        .uri
        .path_and_query()
        .map(|p| p.as_str())
        .unwrap_or("/")
        .to_string();
    let authority = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    parts.uri = match format!("{scheme}://{authority}{pq}").parse() {
        Ok(u) => u,
        Err(_) => return full(StatusCode::BAD_REQUEST, "bad request target"),
    };
    strip_hop_by_hop(&mut parts.headers);
    if websocket {
        parts
            .headers
            .insert(header::CONNECTION, HeaderValue::from_static("upgrade"));
        parts
            .headers
            .insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    }
    parts.headers.remove(header::HOST);
    parts.version = Version::HTTP_11;
    let secret_name = m.secret.as_ref().map(|(n, _)| n.clone());
    if let Some((name, kind)) = &m.secret {
        parts.headers.remove(header::AUTHORIZATION);
        let info = RequestInfo {
            host,
            port,
            method: &method,
            path: &path,
        };
        match kind.inject(&info).await {
            Ok(inj) => apply(&mut parts.headers, inj),
            Err(e) => {
                line.deny(sh.mode, "secret-error");
                tracing::warn!("secret {name}: credential unavailable: {e:#}");
                return full(
                    StatusCode::BAD_GATEWAY,
                    &format!("credential unavailable (secret {name}); see the proxy log"),
                );
            }
        }
    }
    let up = Request::from_parts(parts, body.boxed_unsync());
    let secret_field = secret_name
        .map(|s| format!(" secret={s}"))
        .unwrap_or_default();
    match sh.upstream.request(up).await {
        Ok(mut resp) => {
            info!(
                "allow {}{secret_field} status={}",
                line.fields(),
                resp.status().as_u16()
            );
            if let Some(client_upgrade) = client_upgrade
                && resp.status() == StatusCode::SWITCHING_PROTOCOLS
            {
                return switch_protocols(&line, client_upgrade, &mut resp);
            }
            let (mut parts, body) = resp.into_parts();
            strip_hop_by_hop(&mut parts.headers);
            Response::from_parts(parts, body.boxed_unsync())
        }
        Err(e) => {
            let mut src: Option<&(dyn std::error::Error + 'static)> = Some(&e);
            while let Some(s) = src {
                if let Some(eg) = s.downcast_ref::<EgressError>() {
                    return egress_denied(&line, sh.mode, eg);
                }
                src = s.source();
            }
            let mut msg = e.to_string();
            let mut src = std::error::Error::source(&e);
            while let Some(s) = src {
                msg.push_str(&format!(": {s}"));
                src = s.source();
            }
            info!("error {}{secret_field} error=\"{msg}\"", line.fields());
            full(StatusCode::BAD_GATEWAY, &format!("upstream error: {msg}"))
        }
    }
}

/// `GET` with `Connection: upgrade` and `Upgrade: websocket`.
fn is_websocket_upgrade<B>(req: &Request<B>) -> bool {
    let has = |name: HeaderName, token: &str| {
        req.headers()
            .get_all(name)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .any(|t| t.trim().eq_ignore_ascii_case(token))
    };
    req.method() == hyper::Method::GET
        && has(header::CONNECTION, "upgrade")
        && has(header::UPGRADE, "websocket")
}

/// Answers the client's WebSocket handshake with the upstream's 101 and
/// splices the two upgraded connections once both sides have switched.
fn switch_protocols(
    line: &Line<'_>,
    client_upgrade: hyper::upgrade::OnUpgrade,
    resp: &mut Response<Incoming>,
) -> Response<Body> {
    let upstream_upgrade = hyper::upgrade::on(&mut *resp);
    let fields = line.fields();
    tokio::spawn(async move {
        let (down, up) = match tokio::try_join!(client_upgrade, upstream_upgrade) {
            Ok(pair) => pair,
            Err(e) => {
                debug!("websocket upgrade failed: {e}");
                return;
            }
        };
        let (mut down, mut up) = (TokioIo::new(down), TokioIo::new(up));
        match tokio::io::copy_bidirectional(&mut down, &mut up).await {
            Ok((sent, received)) => {
                debug!("websocket closed {fields} sent={sent} received={received}")
            }
            Err(e) => debug!("websocket ended {fields}: {e}"),
        }
    });
    let mut out = Response::new(Body::default());
    *out.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
    for (name, value) in resp.headers() {
        if name != header::PROXY_AUTHENTICATE {
            out.headers_mut().append(name.clone(), value.clone());
        }
    }
    out
}

/// Adds a secret's headers to an outgoing request.
fn apply(h: &mut HeaderMap, inj: Injection) {
    for n in inj.remove {
        h.remove(n);
    }
    h.insert(header::AUTHORIZATION, inj.authorization);
    for (n, v) in inj.set {
        h.insert(n, v);
    }
    for (n, item) in inj.ensure_item {
        let present: Vec<String> = h
            .get_all(&n)
            .iter()
            .filter_map(|v| v.to_str().ok())
            .flat_map(|v| v.split(','))
            .map(|x| x.trim().to_string())
            .filter(|x| !x.is_empty())
            .collect();
        if present.iter().any(|x| x.eq_ignore_ascii_case(item)) {
            continue;
        }
        let mut all = present;
        all.push(item.to_string());
        if let Ok(v) = HeaderValue::from_str(&all.join(",")) {
            h.insert(n, v);
        }
    }
}

fn strip_hop_by_hop(h: &mut HeaderMap) {
    let listed: Vec<HeaderName> = h
        .get_all(header::CONNECTION)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(','))
        .filter_map(|n| HeaderName::from_bytes(n.trim().as_bytes()).ok())
        .collect();
    for n in listed {
        h.remove(n);
    }
    for n in [
        header::CONNECTION,
        HeaderName::from_static("keep-alive"),
        HeaderName::from_static("proxy-connection"),
        header::PROXY_AUTHENTICATE,
        header::PROXY_AUTHORIZATION,
        header::TE,
        header::TRAILER,
        header::TRANSFER_ENCODING,
        header::UPGRADE,
    ] {
        h.remove(n);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens() {
        let mut h = HeaderMap::new();
        assert_eq!(proxy_token(&h), None);
        h.insert(
            header::PROXY_AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {}", B64.encode("proxy:spt_x:y"))).unwrap(),
        );
        assert_eq!(proxy_token(&h).as_deref(), Some("spt_x:y"));
        h.insert(
            header::PROXY_AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {}", B64.encode(":tok"))).unwrap(),
        );
        assert_eq!(proxy_token(&h).as_deref(), Some("tok"));
        h.insert(
            header::PROXY_AUTHORIZATION,
            HeaderValue::from_static("Bearer abc"),
        );
        assert_eq!(proxy_token(&h).as_deref(), Some("abc"));
        h.insert(
            header::PROXY_AUTHORIZATION,
            HeaderValue::from_str(&format!("Basic {}", B64.encode("proxy:"))).unwrap(),
        );
        assert_eq!(proxy_token(&h), None);
    }

    #[test]
    fn injection() {
        let mut h = HeaderMap::new();
        h.insert("x-api-key", HeaderValue::from_static("dummy"));
        h.insert("anthropic-beta", HeaderValue::from_static("a-1, b-2"));
        h.insert(
            header::AUTHORIZATION,
            HeaderValue::from_static("Bearer guest"),
        );
        let mut inj = Injection::authorization(HeaderValue::from_static("Bearer real"));
        inj.remove = vec![HeaderName::from_static("x-api-key")];
        inj.set = vec![(
            HeaderName::from_static("chatgpt-account-id"),
            HeaderValue::from_static("acc"),
        )];
        inj.ensure_item = vec![
            (HeaderName::from_static("anthropic-beta"), "oauth-1"),
            (HeaderName::from_static("x-list"), "one"),
        ];
        apply(&mut h, inj.clone());
        assert_eq!(h["authorization"], "Bearer real");
        assert!(!h.contains_key("x-api-key"));
        assert_eq!(h["chatgpt-account-id"], "acc");
        assert_eq!(h["anthropic-beta"], "a-1,b-2,oauth-1");
        assert_eq!(h["x-list"], "one");
        // Already present: unchanged.
        apply(&mut h, inj);
        assert_eq!(h["anthropic-beta"], "a-1,b-2,oauth-1");
    }

    #[test]
    fn hop_by_hop() {
        let mut h = HeaderMap::new();
        h.insert(
            header::CONNECTION,
            HeaderValue::from_static("x-foo, keep-alive"),
        );
        h.insert("x-foo", HeaderValue::from_static("1"));
        h.insert("x-bar", HeaderValue::from_static("1"));
        h.insert(header::PROXY_AUTHORIZATION, HeaderValue::from_static("x"));
        strip_hop_by_hop(&mut h);
        assert_eq!(h.len(), 1);
        assert!(h.contains_key("x-bar"));
    }
}
