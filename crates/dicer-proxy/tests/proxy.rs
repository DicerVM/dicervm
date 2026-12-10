//! End-to-end tests: a proxy on loopback, local upstream servers, and
//! clients that speak the proxy protocol by hand.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use bytes::Bytes;
use dicer_proxy::{ListenerConfig, Mode, Proxy, StoreConfig};
use http_body_util::{BodyExt, Full};
use hyper::{Request, Response, StatusCode, body::Incoming, service::service_fn};
use hyper_util::rt::TokioIo;
use rcgen::{BasicConstraints, CertificateParams, IsCa, KeyPair, KeyUsagePurpose, SanType};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName};
use serde_json::{Value, json};
use std::{
    convert::Infallible,
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    time::Duration,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream, UnixStream},
};

// ---------- logs ----------

static LOGS: OnceLock<Arc<Mutex<Vec<u8>>>> = OnceLock::new();

#[derive(Clone)]
struct LogWriter(Arc<Mutex<Vec<u8>>>);
impl Write for LogWriter {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        self.0.lock().unwrap().extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

fn logs() -> Arc<Mutex<Vec<u8>>> {
    LOGS.get_or_init(|| {
        let buf = Arc::new(Mutex::new(Vec::new()));
        let w = LogWriter(buf.clone());
        tracing_subscriber::fmt()
            .with_ansi(false)
            .with_max_level(tracing::Level::DEBUG)
            .with_writer(move || w.clone())
            .init();
        buf
    })
    .clone()
}

fn log_text() -> String {
    String::from_utf8_lossy(&logs().lock().unwrap()).into_owned()
}

// ---------- certificates ----------

/// A CA: certificate PEM, key PEM and certificate DER.
fn make_ca(cn: &str) -> (String, String, CertificateDer<'static>) {
    let key = KeyPair::generate().unwrap();
    let mut p = CertificateParams::default();
    p.distinguished_name.push(rcgen::DnType::CommonName, cn);
    p.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    p.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let c = p.self_signed(&key).unwrap();
    (c.pem(), key.serialize_pem(), c.der().clone())
}

fn provider() -> Arc<rustls::crypto::CryptoProvider> {
    dicer_proxy::tls::provider()
}

fn client_tls(root: &CertificateDer<'static>) -> Arc<rustls::ClientConfig> {
    let mut roots = rustls::RootCertStore::empty();
    roots.add(root.clone()).unwrap();
    let mut c = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_root_certificates(roots)
        .with_no_client_auth();
    c.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()];
    Arc::new(c)
}

// ---------- upstream servers ----------

struct Upstream {
    https: SocketAddr,
    http: SocketAddr,
    echo: SocketAddr,
    root: CertificateDer<'static>,
    hits: Arc<AtomicUsize>,
}

async fn echo(
    mut req: Request<Incoming>,
    hits: Arc<AtomicUsize>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    hits.fetch_add(1, Ordering::SeqCst);
    // WebSocket handshake: answer 101 (reporting the Authorization received)
    // and echo raw bytes on the upgraded connection.
    if req
        .headers()
        .get("upgrade")
        .is_some_and(|v| v.as_bytes().eq_ignore_ascii_case(b"websocket"))
    {
        let saw = req
            .headers()
            .get("authorization")
            .cloned()
            .unwrap_or(hyper::header::HeaderValue::from_static("none"));
        let on = hyper::upgrade::on(&mut req);
        tokio::spawn(async move {
            if let Ok(up) = on.await {
                let (mut r, mut w) = tokio::io::split(TokioIo::new(up));
                let _ = tokio::io::copy(&mut r, &mut w).await;
            }
        });
        let mut r = Response::new(Full::new(Bytes::new()));
        *r.status_mut() = StatusCode::SWITCHING_PROTOCOLS;
        r.headers_mut()
            .insert("connection", "upgrade".parse().unwrap());
        r.headers_mut()
            .insert("upgrade", "websocket".parse().unwrap());
        r.headers_mut().insert("x-saw-auth", saw);
        return Ok(r);
    }
    let mut headers = serde_json::Map::new();
    for (k, v) in req.headers() {
        headers.insert(
            k.to_string(),
            Value::String(v.to_str().unwrap_or("").into()),
        );
    }
    let method = req.method().to_string();
    let path = req
        .uri()
        .path_and_query()
        .map(|p| p.to_string())
        .unwrap_or_default();
    let body = req.into_body().collect().await.unwrap().to_bytes();
    let v = json!({"method": method, "path": path, "headers": headers, "body_len": body.len()});
    Ok(Response::new(Full::new(Bytes::from(v.to_string()))))
}

async fn start_upstream() -> Upstream {
    let ca_key = KeyPair::generate().unwrap();
    let mut cap = CertificateParams::default();
    cap.distinguished_name
        .push(rcgen::DnType::CommonName, "upstream-root");
    cap.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
    cap.key_usages = vec![
        KeyUsagePurpose::KeyCertSign,
        KeyUsagePurpose::DigitalSignature,
    ];
    let root = cap.self_signed(&ca_key).unwrap().der().clone();
    let issuer = rcgen::Issuer::new(cap, ca_key);
    let mut lp = CertificateParams::default();
    lp.subject_alt_names = vec![
        SanType::DnsName("localhost".try_into().unwrap()),
        SanType::IpAddress("127.0.0.1".parse().unwrap()),
    ];
    let lk = KeyPair::generate().unwrap();
    let leaf = lp.signed_by(&lk, &issuer).unwrap();
    let mut sc = rustls::ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(
            vec![leaf.der().clone()],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(lk.serialize_der())),
        )
        .unwrap();
    sc.alpn_protocols = vec![b"http/1.1".to_vec()];
    let acceptor = tokio_rustls::TlsAcceptor::from(Arc::new(sc));
    let hits = Arc::new(AtomicUsize::new(0));

    let tl = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let https = tl.local_addr().unwrap();
    let h = hits.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = tl.accept().await.unwrap();
            let (acceptor, h) = (acceptor.clone(), h.clone());
            tokio::spawn(async move {
                let Ok(tls) = acceptor.accept(s).await else {
                    return;
                };
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(tls), service_fn(move |r| echo(r, h.clone())))
                    .with_upgrades()
                    .await;
            });
        }
    });
    let pl = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let http = pl.local_addr().unwrap();
    let h = hits.clone();
    tokio::spawn(async move {
        loop {
            let (s, _) = pl.accept().await.unwrap();
            let h = h.clone();
            tokio::spawn(async move {
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), service_fn(move |r| echo(r, h.clone())))
                    .await;
            });
        }
    });
    let el = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = el.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = el.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
            });
        }
    });
    Upstream {
        https,
        http,
        echo: echo_addr,
        root,
        hits,
    }
}

// ---------- the proxy ----------

struct Env {
    _dir: tempfile::TempDir,
    dir: PathBuf,
    proxy: Option<Running>,
    group_root: CertificateDer<'static>,
    up: Upstream,
}

impl Env {
    fn p(&self) -> &Running {
        self.proxy.as_ref().unwrap()
    }
}

struct Config {
    store: StoreConfig,
    listener: ListenerConfig,
}

/// A proxy with one listener pair and the admin API on a Unix socket.
struct Running {
    proxy: Proxy,
    http_addr: SocketAddr,
    https_addr: SocketAddr,
    admin_socket: PathBuf,
}

impl Running {
    async fn shutdown(self) {
        self.proxy.shutdown().await;
    }
}

async fn start(cfg: Config) -> anyhow::Result<Running> {
    let sock = cfg.store.dir.join("admin.sock");
    let proxy = Proxy::open(cfg.store).await?;
    let l = proxy.listen(cfg.listener).await?;
    proxy.serve_admin_socket(&sock)?;
    Ok(Running {
        proxy,
        http_addr: l.http_addr,
        https_addr: l.https_addr,
        admin_socket: sock,
    })
}

fn listener(
    group: &str,
    ca: &(String, String),
    bind: &str,
    mode: Mode,
    deny: &[&str],
) -> ListenerConfig {
    ListenerConfig {
        hostgroup: group.into(),
        ca_cert_pem: ca.0.clone(),
        ca_key_pem: ca.1.clone(),
        bind: bind.parse().unwrap(),
        http_port: 0,
        https_port: 0,
        sans: vec!["localhost".into()],
        deny_cidrs: deny.iter().map(|d| d.parse().unwrap()).collect(),
        mode,
        trace: true,
    }
}

fn store_config(dir: &Path, up: &Upstream) -> StoreConfig {
    StoreConfig {
        dir: dir.join("proxy"),
        seal_key_file: dir.join("proxy/mk"),
        upstream_roots: Some(vec![up.root.clone()]),
    }
}

fn config(dir: &Path, ca: &(String, String), up: &Upstream, mode: Mode, deny: &[&str]) -> Config {
    Config {
        store: store_config(dir, up),
        listener: listener("sbox", ca, "127.0.0.1", mode, deny),
    }
}

async fn env_with(mode: Mode, deny: &[&str]) -> Env {
    logs();
    let d = tempfile::tempdir().unwrap();
    let up = start_upstream().await;
    let (cert, key, root) = make_ca("group-ca");
    let proxy = start(config(d.path(), &(cert, key), &up, mode, deny))
        .await
        .unwrap();
    Env {
        dir: d.path().to_path_buf(),
        _dir: d,
        proxy: Some(proxy),
        group_root: root,
        up,
    }
}

async fn env() -> Env {
    env_with(Mode::Strict, &[]).await
}

// ---------- admin client ----------

async fn admin(sock: &Path, method: &str, path: &str, body: Option<Value>) -> (StatusCode, Value) {
    let s = UnixStream::connect(sock).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(s))
        .await
        .unwrap();
    tokio::spawn(conn);
    let req = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost")
        .header("content-type", "application/json")
        .body(Full::new(Bytes::from(
            body.map(|b| b.to_string()).unwrap_or_default(),
        )))
        .unwrap();
    tx.ready().await.unwrap();
    let res = tx.send_request(req).await.unwrap();
    let status = res.status();
    let b = res.into_body().collect().await.unwrap().to_bytes();
    let v = if b.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&b).unwrap_or(Value::String(String::from_utf8_lossy(&b).into()))
    };
    (status, v)
}

async fn create_client(e: &Env, name: &str) -> String {
    let (s, v) = admin(
        &e.p().admin_socket,
        "POST",
        "/proxy/v1/clients",
        Some(json!({"name": name})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    v["token"].as_str().unwrap().to_string()
}

async fn allow(e: &Env, body: Value) {
    let (s, v) = admin(&e.p().admin_socket, "POST", "/proxy/v1/allows", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

// ---------- proxy clients ----------

trait Io: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> Io for T {}

fn basic(token: &str) -> String {
    format!("Basic {}", B64.encode(format!("proxy:{token}")))
}

/// Connects to a proxy listener, over TLS when `tls_root` is given.
async fn dial(addr: SocketAddr, tls_root: Option<&CertificateDer<'static>>) -> Box<dyn Io> {
    let s = TcpStream::connect(addr).await.unwrap();
    match tls_root {
        None => Box::new(s),
        Some(root) => {
            let c = tokio_rustls::TlsConnector::from(client_tls(root));
            let name = ServerName::try_from("127.0.0.1").unwrap();
            Box::new(c.connect(name, s).await.unwrap())
        }
    }
}

/// Sends CONNECT; returns the status and, on 200, the tunnel.
async fn connect(
    addr: SocketAddr,
    tls_root: Option<&CertificateDer<'static>>,
    target: &str,
    token: Option<&str>,
) -> (u16, Option<Box<dyn Io>>) {
    let mut s = dial(addr, tls_root).await;
    let mut req = format!("CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n");
    if let Some(t) = token {
        req.push_str(&format!("Proxy-Authorization: {}\r\n", basic(t)));
    }
    req.push_str("\r\n");
    s.write_all(req.as_bytes()).await.unwrap();
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).await.unwrap() == 0 {
            break;
        }
        head.push(b[0]);
    }
    let text = String::from_utf8_lossy(&head);
    let code: u16 = text
        .split_whitespace()
        .nth(1)
        .and_then(|c| c.parse().ok())
        .unwrap_or(0);
    (code, (code == 200).then_some(s))
}

type Sender = hyper::client::conn::http1::SendRequest<Full<Bytes>>;

/// CONNECT, then TLS to `host` through the tunnel; returns an HTTP/1.1 sender.
async fn https_session(
    e: &Env,
    via_tls: bool,
    host: &str,
    port: u16,
    token: &str,
) -> Result<Sender, u16> {
    let addr = if via_tls {
        e.p().https_addr
    } else {
        e.p().http_addr
    };
    let root = via_tls.then_some(&e.group_root);
    let (code, tunnel) = connect(addr, root, &format!("{host}:{port}"), Some(token)).await;
    let tunnel = tunnel.ok_or(code)?;
    let c = tokio_rustls::TlsConnector::from(client_tls(&e.group_root));
    let tls = c
        .connect(ServerName::try_from(host.to_string()).unwrap(), tunnel)
        .await
        .unwrap();
    assert_eq!(tls.get_ref().1.alpn_protocol(), Some(&b"http/1.1"[..]));
    let (tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(conn);
    Ok(tx)
}

async fn send(tx: &mut Sender, method: &str, path: &str, auth: Option<&str>) -> (u16, Value) {
    let mut b = Request::builder()
        .method(method)
        .uri(path)
        .header("host", "localhost");
    if let Some(a) = auth {
        b = b.header("authorization", a);
    }
    // On a reused keep-alive connection, wait until hyper has finished with
    // the previous response before sending the next request.
    tx.ready().await.unwrap();
    let res = tx
        .send_request(b.body(Full::new(Bytes::new())).unwrap())
        .await
        .unwrap();
    let s = res.status().as_u16();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (s, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

async fn https_get(e: &Env, host: &str, port: u16, token: &str, method: &str, path: &str) -> u16 {
    match https_session(e, true, host, port, token).await {
        Ok(mut tx) => send(&mut tx, method, path, None).await.0,
        Err(code) => code,
    }
}

/// An absolute-form http:// request through the plain listener.
async fn plain_get(e: &Env, url: &str, token: Option<&str>, auth: Option<&str>) -> (u16, Value) {
    let s = TcpStream::connect(e.p().http_addr).await.unwrap();
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(s))
        .await
        .unwrap();
    tokio::spawn(conn);
    let mut b = Request::builder().method("GET").uri(url);
    if let Some(t) = token {
        b = b.header("proxy-authorization", basic(t));
    }
    if let Some(a) = auth {
        b = b.header("authorization", a);
    }
    // On a reused keep-alive connection, wait until hyper has finished with
    // the previous response before sending the next request.
    tx.ready().await.unwrap();
    let res = tx
        .send_request(b.body(Full::new(Bytes::new())).unwrap())
        .await
        .unwrap();
    let s = res.status().as_u16();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (s, serde_json::from_slice(&body).unwrap_or(Value::Null))
}

// ---------- tests ----------

#[tokio::test(flavor = "multi_thread")]
async fn authentication_and_default_deny() {
    let e = env().await;
    let port = e.up.https.port();
    let token = create_client(&e, "auth-1").await;
    let target = format!("localhost:{port}");
    assert_eq!(connect(e.p().http_addr, None, &target, None).await.0, 407);
    assert_eq!(
        connect(e.p().http_addr, None, &target, Some("wrong"))
            .await
            .0,
        407
    );
    assert_eq!(
        connect(e.p().https_addr, Some(&e.group_root), &target, None)
            .await
            .0,
        407
    );
    // Authenticated, but no rule.
    assert_eq!(
        connect(e.p().http_addr, None, &target, Some(&token))
            .await
            .0,
        403
    );
    let url = format!("http://localhost:{}/x", e.up.http.port());
    assert_eq!(plain_get(&e, &url, None, None).await.0, 407);
    assert_eq!(plain_get(&e, &url, Some(&token), None).await.0, 403);
    assert!(log_text().contains(&format!(
        "deny client=auth-1 method=CONNECT scheme=https host=localhost port={port} mode=strict reason=no-rule"
    )));
    assert_eq!(e.up.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn allow_with_method_and_path_filters() {
    let e = env().await;
    let port = e.up.https.port();
    let token = create_client(&e, "filters-1").await;
    allow(&e, json!({"client": "filters-1", "host": "localhost", "ports": [port], "methods": ["get"], "paths": ["/v1/*", "/exact"]})).await;

    for via_tls in [false, true] {
        let mut tx = https_session(&e, via_tls, "localhost", port, &token)
            .await
            .unwrap();
        let (s, v) = send(&mut tx, "GET", "/v1/models?x=1", None).await;
        assert_eq!(s, 200);
        assert_eq!(v["path"], "/v1/models?x=1");
        assert_eq!(v["headers"]["host"], format!("localhost:{port}"));
        assert!(v["headers"].get("proxy-authorization").is_none());
        // Same connection: keep-alive through the interception.
        assert_eq!(send(&mut tx, "GET", "/exact", None).await.0, 200);
        assert_eq!(send(&mut tx, "POST", "/v1/models", None).await.0, 403);
        assert_eq!(send(&mut tx, "GET", "/v2/models", None).await.0, 403);
        assert_eq!(send(&mut tx, "GET", "/v1/../admin", None).await.0, 403);
        assert_eq!(send(&mut tx, "GET", "/exact/more", None).await.0, 403);
    }
    // Ports not listed are refused at CONNECT.
    assert_eq!(
        https_get(&e, "localhost", 443, &token, "GET", "/v1/x").await,
        403
    );
    assert!(log_text().contains(&format!(
        "deny client=filters-1 method=POST scheme=https host=localhost port={port} path=/v1/models mode=strict reason=no-rule"
    )));
    assert!(log_text().contains(&format!(
        "allow client=filters-1 method=GET scheme=https host=localhost port={port} path=/v1/models status=200"
    )));
}

#[tokio::test(flavor = "multi_thread")]
async fn secrets_are_injected() {
    let e = env().await;
    let port = e.up.https.port();
    let sock = e.p().admin_socket.clone();
    let token = create_client(&e, "inject-1").await;
    let (s, _) = admin(
        &sock,
        "POST",
        "/proxy/v1/secrets",
        Some(json!({"name": "llm", "host": "localhost", "value": "sk-real"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    allow(&e, json!({"client": "inject-1", "host": "localhost", "ports": [port], "secret": "llm", "paths": ["/llm/*"]})).await;
    let (s, _) = admin(
        &sock,
        "POST",
        "/proxy/v1/secrets",
        Some(json!({"name": "gw", "host": "localhost", "type": "basic", "value": "admin:s3cr3t"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    allow(&e, json!({"client": "inject-1", "host": "localhost", "ports": [port], "secret": "gw", "paths": ["/gw"]})).await;
    allow(
        &e,
        json!({"client": "inject-1", "host": "localhost", "ports": [port], "paths": ["/plain"]}),
    )
    .await;

    let mut tx = https_session(&e, true, "localhost", port, &token)
        .await
        .unwrap();
    let (s, v) = send(&mut tx, "GET", "/llm/chat", Some("Bearer fake-from-vm")).await;
    assert_eq!(s, 200);
    assert_eq!(v["headers"]["authorization"], "Bearer sk-real");
    let (_, v) = send(&mut tx, "GET", "/gw", None).await;
    assert_eq!(
        v["headers"]["authorization"],
        format!("Basic {}", B64.encode("admin:s3cr3t"))
    );
    // No secret on the rule: the client's own header is passed on.
    let (_, v) = send(&mut tx, "GET", "/plain", Some("Bearer mine")).await;
    assert_eq!(v["headers"]["authorization"], "Bearer mine");

    // Plain HTTP gets the same treatment.
    let hport = e.up.http.port();
    allow(
        &e,
        json!({"client": "inject-1", "host": "localhost", "ports": [hport], "secret": "llm"}),
    )
    .await;
    let (s, v) = plain_get(
        &e,
        &format!("http://localhost:{hport}/p?q=1"),
        Some(&token),
        Some("Bearer vm"),
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(v["path"], "/p?q=1");
    assert_eq!(v["headers"]["authorization"], "Bearer sk-real");
    assert!(v["headers"].get("proxy-authorization").is_none());

    // A deleted secret stops its rules from matching.
    let (s, _) = admin(&sock, "DELETE", "/proxy/v1/secrets/llm", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(send(&mut tx, "GET", "/llm/chat", None).await.0, 403);

    // The value never appears on disk or in the API.
    let (_, list) = admin(&sock, "GET", "/proxy/v1/secrets", None).await;
    assert!(!list.to_string().contains("s3cr3t"));
    let state = std::fs::read(e.dir.join("proxy/state.json")).unwrap();
    assert!(!String::from_utf8_lossy(&state).contains("s3cr3t"));
}

#[tokio::test(flavor = "multi_thread")]
async fn rules_expire_and_revocation_is_immediate() {
    let e = env().await;
    let port = e.up.https.port();
    let sock = e.p().admin_socket.clone();
    let token = create_client(&e, "ttl-1").await;
    allow(
        &e,
        json!({"client": "ttl-1", "host": "localhost", "ports": [port], "ttl_seconds": 1}),
    )
    .await;
    let (_, rules) = admin(&sock, "GET", "/proxy/v1/clients/ttl-1", None).await;
    assert_ne!(rules[0]["expires"], "0001-01-01T00:00:00Z");
    assert_eq!(
        https_get(&e, "localhost", port, &token, "GET", "/").await,
        200
    );
    tokio::time::sleep(Duration::from_millis(1300)).await;
    assert_eq!(
        https_get(&e, "localhost", port, &token, "GET", "/").await,
        403
    );
    let (_, rules) = admin(&sock, "GET", "/proxy/v1/clients/ttl-1", None).await;
    assert_eq!(rules, json!([]));

    // Revoking applies to the next request on an open connection.
    allow(
        &e,
        json!({"client": "ttl-1", "host": "localhost", "ports": [port]}),
    )
    .await;
    let mut tx = https_session(&e, false, "localhost", port, &token)
        .await
        .unwrap();
    assert_eq!(send(&mut tx, "GET", "/a", None).await.0, 200);
    let (s, _) = admin(&sock, "DELETE", "/proxy/v1/allows/ttl-1/localhost", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    assert_eq!(send(&mut tx, "GET", "/a", None).await.0, 403);
}

#[tokio::test(flavor = "multi_thread")]
async fn passthrough_splices_tcp() {
    let e = env().await;
    let port = e.up.echo.port();
    let token = create_client(&e, "pt-1").await;
    let target = format!("localhost:{port}");
    assert_eq!(
        connect(e.p().http_addr, None, &target, Some(&token))
            .await
            .0,
        403
    );
    allow(
        &e,
        json!({"client": "pt-1", "host": "localhost", "ports": [port], "passthrough": true}),
    )
    .await;
    for root in [None, Some(&e.group_root)] {
        let addr = if root.is_some() {
            e.p().https_addr
        } else {
            e.p().http_addr
        };
        let (code, tunnel) = connect(addr, root, &target, Some(&token)).await;
        assert_eq!(code, 200);
        let mut t = tunnel.unwrap();
        t.write_all(b"not tls at all\n").await.unwrap();
        let mut buf = [0u8; 15];
        t.read_exact(&mut buf).await.unwrap();
        assert_eq!(&buf, b"not tls at all\n");
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn audit_mode_logs_the_path_and_never_dials() {
    let e = env_with(Mode::Audit, &[]).await;
    let port = e.up.https.port();
    let token = create_client(&e, "audit-1").await;
    let mut tx = https_session(&e, true, "localhost", port, &token)
        .await
        .unwrap();
    assert_eq!(send(&mut tx, "GET", "/v1/models", None).await.0, 403);
    assert!(log_text().contains(&format!(
        "deny client=audit-1 method=GET scheme=https host=localhost port={port} path=/v1/models mode=audit reason=no-rule"
    )));
    assert_eq!(e.up.hits.load(Ordering::SeqCst), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn denied_ranges_win_over_rules() {
    let e = env_with(Mode::Strict, &["127.0.0.0/8"]).await;
    let token = create_client(&e, "deny-1").await;
    allow(&e, json!({"client": "deny-1", "host": "*", "ports": [e.up.https.port(), e.up.http.port(), e.up.echo.port()]})).await;
    allow(&e, json!({"client": "deny-1", "host": "localhost", "ports": [e.up.echo.port()], "passthrough": true})).await;
    assert_eq!(
        https_get(&e, "localhost", e.up.https.port(), &token, "GET", "/").await,
        403
    );
    assert_eq!(
        https_get(&e, "127.0.0.1", e.up.https.port(), &token, "GET", "/").await,
        403
    );
    let url = format!("http://127.0.0.1:{}/", e.up.http.port());
    assert_eq!(plain_get(&e, &url, Some(&token), None).await.0, 403);
    let target = format!("localhost:{}", e.up.echo.port());
    assert_eq!(
        connect(e.p().http_addr, None, &target, Some(&token))
            .await
            .0,
        403
    );
    assert_eq!(e.up.hits.load(Ordering::SeqCst), 0);
    assert!(log_text().contains("client=deny-1") && log_text().contains("reason=deny-cidr"));
}

#[tokio::test(flavor = "multi_thread")]
async fn admin_api_status_codes() {
    let e = env().await;
    let sock = e.p().admin_socket.clone();
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&sock).unwrap().permissions().mode() & 0o777,
        0o600
    );
    let a = |m: &'static str, p: &'static str, b: Option<Value>| {
        let sock = sock.clone();
        async move { admin(&sock, m, p, b).await }
    };

    // DicerVM extension: listener details for configuring guests.
    let (s, v) = a("GET", "/proxy/v1/info", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(v["bind"], "127.0.0.1");
    assert_eq!(v["hostgroup"], "sbox");
    assert_eq!(v["mode"], "strict");
    assert_eq!(v["https_port"], e.p().https_addr.port());
    assert_eq!(v["http_port"], e.p().http_addr.port());

    let (s, v) = a(
        "POST",
        "/proxy/v1/clients",
        Some(json!({"name": "web-1", "token": "my-token"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["token"], "my-token");
    assert!(v["created_at"].is_string());
    assert_eq!(
        a("POST", "/proxy/v1/clients", Some(json!({"name": "web-1"})))
            .await
            .0,
        StatusCode::CONFLICT
    );
    assert_eq!(
        a("POST", "/proxy/v1/clients", Some(json!({}))).await.0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        a(
            "POST",
            "/proxy/v1/clients",
            Some(json!({"name": "bad name"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (s, v) = a("GET", "/proxy/v1/clients", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v.as_array().unwrap().len(), 1);
    assert!(v[0].get("token").is_none());
    let (s, v) = a("GET", "/proxy/v1/clients/web-1", None).await;
    assert_eq!((s, v), (StatusCode::OK, json!([])));
    assert_eq!(
        a("GET", "/proxy/v1/clients/nope", None).await.0,
        StatusCode::NOT_FOUND
    );

    let sec = json!({"name": "k", "host": "api.example.com", "type": "bearer", "value": "v1"});
    assert_eq!(
        a("POST", "/proxy/v1/secrets", Some(sec.clone())).await.0,
        StatusCode::CREATED
    );
    assert_eq!(
        a("POST", "/proxy/v1/secrets", Some(sec.clone())).await.0,
        StatusCode::CONFLICT
    );
    let mut forced = sec.clone();
    forced["force"] = json!(true);
    assert_eq!(
        a("POST", "/proxy/v1/secrets", Some(forced)).await.0,
        StatusCode::CREATED
    );
    let (s, v) = a("POST", "/proxy/v1/secrets", Some(json!({"name": "c", "host": "api.anthropic.com", "type": "oauth-claude", "value": "{}"}))).await;
    assert_eq!(s, StatusCode::BAD_REQUEST);
    assert!(
        v["error"]
            .as_str()
            .unwrap()
            .contains("oauth-claude: no refreshToken"),
        "{v}"
    );
    assert_eq!(
        a(
            "POST",
            "/proxy/v1/secrets",
            Some(json!({"name": "b", "host": "h", "type": "basic", "value": "nocolon"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    let (s, v) = a("GET", "/proxy/v1/secrets", None).await;
    assert_eq!(s, StatusCode::OK);
    assert_eq!(v[0]["type"], "bearer");
    assert_eq!(v[0]["refreshed_at"], "0001-01-01T00:00:00Z");
    assert_ne!(v[0]["updated_at"], "0001-01-01T00:00:00Z");
    assert!(v[0].get("value").is_none());

    let (s, v) = a("POST", "/proxy/v1/allows", Some(json!({"client": "web-1", "host": "Registry.example.com", "methods": ["GET"], "ports": [5000, 8443], "ttl_seconds": 600}))).await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(v["host"], "registry.example.com");
    assert_eq!(v["ports"], json!([5000, 8443]));
    assert!(v["expires"].as_str().unwrap().starts_with('2'));
    let (s, v) = a(
        "POST",
        "/proxy/v1/allows",
        Some(json!({"client": "web-1", "host": "github.com"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);
    assert_eq!(
        v,
        json!({"host": "github.com", "expires": "0001-01-01T00:00:00Z"})
    );
    assert_eq!(
        a(
            "POST",
            "/proxy/v1/allows",
            Some(json!({"client": "nope", "host": "x.com"}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        a(
            "POST",
            "/proxy/v1/allows",
            Some(json!({"client": "web-1", "host": "x.com", "secret": "missing"}))
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        a(
            "POST",
            "/proxy/v1/allows",
            Some(json!({"client": "web-1", "host": "x.com", "passthrough": true, "secret": "k"}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        a(
            "POST",
            "/proxy/v1/allows",
            Some(json!({"client": "web-1", "host": "x.com", "ports": [70000]}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        a("POST", "/proxy/v1/allows", Some(json!({"client": "web-1"})))
            .await
            .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        a("POST", "/proxy/v1/allows", None).await.0,
        StatusCode::BAD_REQUEST
    );
    let (_, rules) = a("GET", "/proxy/v1/clients/web-1", None).await;
    assert_eq!(rules.as_array().unwrap().len(), 2);
    assert_eq!(rules[1]["host"], "github.com");

    let tuple = json!({"client": "web-1", "host": "REGISTRY.example.com", "methods": ["get"], "ports": [8443, 5000]});
    assert_eq!(
        a("POST", "/proxy/v1/allows/revoke", Some(tuple.clone()))
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        a("POST", "/proxy/v1/allows/revoke", Some(tuple)).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        a("DELETE", "/proxy/v1/allows/web-1/github.com", None)
            .await
            .0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        a("DELETE", "/proxy/v1/allows/web-1/github.com", None)
            .await
            .0,
        StatusCode::NOT_FOUND
    );

    assert_eq!(
        a("DELETE", "/proxy/v1/secrets/k", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        a("DELETE", "/proxy/v1/secrets/k", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        a("DELETE", "/proxy/v1/clients/web-1", None).await.0,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        a("DELETE", "/proxy/v1/clients/web-1", None).await.0,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        a("GET", "/proxy/v1/nothing", None).await.0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn state_survives_restart_and_wrong_key_fails() {
    let mut e = env().await;
    let port = e.up.https.port();
    let token = create_client(&e, "restart-1").await;
    allow(
        &e,
        json!({"client": "restart-1", "host": "localhost", "ports": [port]}),
    )
    .await;
    let proxy_crt = std::fs::read(e.dir.join("proxy/proxy-sbox.crt")).unwrap();
    let ca_pem;
    let ca_key;
    {
        // Recover the group CA used by this env from the proxy chain is not
        // possible (no key), so restart with a fresh config sharing the dir.
        e.proxy.take().unwrap().shutdown().await;
        let (c, k, root) = make_ca("group-ca-2");
        ca_pem = c;
        ca_key = k;
        e.group_root = root;
    }
    let p = start(config(
        &e.dir,
        &(ca_pem.clone(), ca_key.clone()),
        &e.up,
        Mode::Strict,
        &[],
    ))
    .await
    .unwrap();
    // A different CA: the listener certificate was reissued.
    assert_ne!(
        std::fs::read(e.dir.join("proxy/proxy-sbox.crt")).unwrap(),
        proxy_crt
    );
    e.proxy = Some(p);
    assert_eq!(
        https_get(&e, "localhost", port, &token, "GET", "/").await,
        200
    );
    e.proxy.take().unwrap().shutdown().await;

    std::fs::write(e.dir.join("proxy/mk"), format!("{}\n", "ab".repeat(32))).unwrap();
    let err = start(config(
        &e.dir,
        &(ca_pem.clone(), ca_key.clone()),
        &e.up,
        Mode::Strict,
        &[],
    ))
    .await
    .err()
    .unwrap();
    assert!(
        format!("{err:#}").contains("Open sealed proxy state")
            && format!("{err:#}")
                .contains("unwrap data key: cipher: message authentication failed"),
        "{err:#}"
    );
    // A missing key with existing state is an error too, not a new key.
    std::fs::remove_file(e.dir.join("proxy/mk")).unwrap();
    assert!(
        start(config(&e.dir, &(ca_pem, ca_key), &e.up, Mode::Strict, &[]))
            .await
            .is_err()
    );
    assert!(!e.dir.join("proxy/mk").exists());
}

/// CONNECT through a plain listener, then TLS to `host` trusting only
/// `root`; the GET's status, or the CONNECT's on refusal, or 0 when the
/// TLS handshake fails.
async fn get_via(
    http_addr: SocketAddr,
    root: &CertificateDer<'static>,
    host: &str,
    port: u16,
    token: &str,
) -> u16 {
    let (code, tunnel) = connect(http_addr, None, &format!("{host}:{port}"), Some(token)).await;
    let Some(tunnel) = tunnel else {
        return code;
    };
    let c = tokio_rustls::TlsConnector::from(client_tls(root));
    let Ok(tls) = c
        .connect(ServerName::try_from(host.to_string()).unwrap(), tunnel)
        .await
    else {
        return 0;
    };
    let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
        .await
        .unwrap();
    tokio::spawn(conn);
    send(&mut tx, "GET", "/", None).await.0
}

#[tokio::test(flavor = "multi_thread")]
async fn one_store_two_host_groups() {
    logs();
    let d = tempfile::tempdir().unwrap();
    let up = start_upstream().await;
    let port = up.https.port();
    let (ca_a, key_a, root_a) = make_ca("group-a");
    let (ca_b, key_b, root_b) = make_ca("group-b");
    let proxy = Proxy::open(store_config(d.path(), &up)).await.unwrap();
    let a = proxy
        .listen(listener(
            "ga",
            &(ca_a.clone(), key_a.clone()),
            "127.0.0.1",
            Mode::Strict,
            &[],
        ))
        .await
        .unwrap();
    let b = proxy
        .listen(listener(
            "gb",
            &(ca_b, key_b),
            "127.0.0.2",
            Mode::Strict,
            &[],
        ))
        .await
        .unwrap();
    assert_eq!(b.info.bind, "127.0.0.2");
    // One listener pair per host group.
    assert!(
        proxy
            .listen(listener(
                "ga",
                &(ca_a, key_a),
                "127.0.0.3",
                Mode::Strict,
                &[]
            ))
            .await
            .is_err()
    );
    // Each group has its own listener certificate.
    for g in ["ga", "gb"] {
        assert!(proxy.cert_files(g).0.is_file());
    }
    let sock = d.path().join("admin.sock");
    proxy.serve_admin_socket(&sock).unwrap();

    let (s, v) = admin(&sock, "GET", "/proxy/v1/info", None).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{v}");
    assert!(v["error"].as_str().unwrap().contains("ga, gb"), "{v}");
    let (s, v) = admin(&sock, "GET", "/proxy/v1/info?hostgroup=gb", None).await;
    assert_eq!(s, StatusCode::OK, "{v}");
    assert_eq!(
        serde_json::from_value::<dicer_proxy::ProxyInfo>(v).unwrap(),
        b.info
    );
    let (s, _) = admin(&sock, "GET", "/proxy/v1/info?hostgroup=gc", None).await;
    assert_eq!(s, StatusCode::NOT_FOUND);

    let (s, v) = admin(
        &sock,
        "POST",
        "/proxy/v1/clients",
        Some(json!({"name": "vm-1"})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
    let token = v["token"].as_str().unwrap().to_string();
    let (s, _) = admin(
        &sock,
        "POST",
        "/proxy/v1/allows",
        Some(json!({"client": "vm-1", "host": "localhost", "ports": [port]})),
    )
    .await;
    assert_eq!(s, StatusCode::CREATED);

    // The client works through both listeners; each signs its leaves with
    // its own group's CA.
    assert_eq!(
        get_via(a.http_addr, &root_a, "localhost", port, &token).await,
        200
    );
    assert_eq!(
        get_via(b.http_addr, &root_b, "localhost", port, &token).await,
        200
    );
    assert_eq!(
        get_via(a.http_addr, &root_b, "localhost", port, &token).await,
        0
    );
    assert_eq!(
        get_via(b.http_addr, &root_a, "localhost", port, &token).await,
        0
    );

    // A revoked rule stops matching on both at once.
    let (s, _) = admin(&sock, "DELETE", "/proxy/v1/allows/vm-1/localhost", None).await;
    assert_eq!(s, StatusCode::NO_CONTENT);
    for addr in [a.http_addr, b.http_addr] {
        assert_eq!(get_via(addr, &root_a, "localhost", port, &token).await, 403);
    }
    proxy.shutdown().await;
    assert!(proxy.listeners().is_empty());
}

// ---------- adopted (OAuth / GitHub App) secrets ----------

type TokenHandler = dyn Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync;

/// A mock token / GitHub API server: `f(method, path, params)`, where
/// params is the JSON or form body as a JSON object.
async fn token_server(
    f: impl Fn(&str, &str, &Value) -> (u16, Value) + Send + Sync + 'static,
) -> (String, Arc<AtomicUsize>) {
    let calls = Arc::new(AtomicUsize::new(0));
    let f: Arc<TokenHandler> = Arc::new(f);
    let c = calls.clone();
    let app =
        axum::Router::new().fallback(move |method: hyper::Method, uri: hyper::Uri, body: Bytes| {
            let (f, c) = (f.clone(), c.clone());
            async move {
                c.fetch_add(1, Ordering::SeqCst);
                let text = String::from_utf8_lossy(&body).into_owned();
                let params = serde_json::from_str::<Value>(&text).unwrap_or_else(|_| {
                    Value::Object(
                        text.split('&')
                            .filter_map(|kv| kv.split_once('='))
                            .map(|(k, v)| (k.to_string(), Value::String(v.to_string())))
                            .collect(),
                    )
                });
                let (s, v) = f(method.as_str(), uri.path(), &params);
                (
                    StatusCode::from_u16(s).unwrap(),
                    [("content-type", "application/json")],
                    v.to_string(),
                )
            }
        });
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    (url, calls)
}

async fn create_secret(e: &Env, body: Value) {
    let (s, v) = admin(&e.p().admin_socket, "POST", "/proxy/v1/secrets", Some(body)).await;
    assert_eq!(s, StatusCode::CREATED, "{v}");
}

async fn send_with(tx: &mut Sender, path: &str, headers: &[(&str, &str)]) -> (u16, Value) {
    let mut b = Request::builder()
        .method("GET")
        .uri(path)
        .header("host", "localhost");
    for (k, v) in headers {
        b = b.header(*k, *v);
    }
    tx.ready().await.unwrap();
    let res = tx
        .send_request(b.body(Full::new(Bytes::new())).unwrap())
        .await
        .unwrap();
    let s = res.status().as_u16();
    let body = res.into_body().collect().await.unwrap().to_bytes();
    (
        s,
        serde_json::from_slice(&body)
            .unwrap_or_else(|_| Value::String(String::from_utf8_lossy(&body).into())),
    )
}

async fn wait_refreshed(e: &Env, name: &str) -> Value {
    for _ in 0..100 {
        let (_, list) = admin(&e.p().admin_socket, "GET", "/proxy/v1/secrets", None).await;
        let s = list
            .as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == name)
            .unwrap()
            .clone();
        if s["refreshed_at"] != "0001-01-01T00:00:00Z" {
            return s;
        }
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    panic!("secret {name} was not refreshed");
}

fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_millis() as i64
}

#[tokio::test(flavor = "multi_thread")]
async fn adopted_secrets_refresh_and_inject() {
    let mut e = env().await;
    let port = e.up.https.port();
    let token = create_client(&e, "oauth-1").await;

    // Claude: rotating refresh tokens.
    let (claude_url, claude_calls) = token_server(|m, p, params| {
        assert_eq!((m, p), ("POST", "/v1/oauth/token"));
        assert_eq!(params["grant_type"], "refresh_token");
        assert_eq!(params["client_id"], "9d1c250a-e61b-44d9-88ed-5944d1962f5e");
        let n: u32 = params["refresh_token"]
            .as_str()
            .unwrap()
            .trim_start_matches("claude-rt-")
            .parse()
            .unwrap();
        (
            200,
            json!({"access_token": format!("claude-at-{}", n + 1), "refresh_token": format!("claude-rt-{}", n + 1), "expires_in": 3600}),
        )
    })
    .await;
    // Expires within the refresh margin.
    let soon = now_ms() + 60_000;
    create_secret(
        &e,
        json!({"name": "claude", "host": "localhost", "type": "oauth-claude", "value": json!({
            "claudeAiOauth": {"accessToken": "claude-at-0", "refreshToken": "claude-rt-0", "expiresAt": soon, "scopes": ["user:inference"]},
            "token_endpoint": format!("{claude_url}/v1/oauth/token"),
        }).to_string()}),
    )
    .await;
    allow(&e, json!({"client": "oauth-1", "host": "localhost", "ports": [port], "secret": "claude", "paths": ["/v1/messages"]})).await;
    // Refreshed in the background, before any request.
    let info = wait_refreshed(&e, "claude").await;
    assert_ne!(info["adopted_at"], "0001-01-01T00:00:00Z");
    assert_eq!(info["type"], "oauth-claude");

    // Codex: no known expiry, so no refresh; account header injected.
    create_secret(
        &e,
        json!({"name": "codex", "host": "localhost", "type": "oauth-codex", "value": r#"{"tokens":{"access_token":"codex-at","refresh_token":"codex-rt","account_id":"acct-1"}}"#}),
    )
    .await;
    allow(&e, json!({"client": "oauth-1", "host": "localhost", "ports": [port], "secret": "codex", "paths": ["/backend-api/*"]})).await;

    // xAI whose refresh token was revoked.
    let (xai_url, _) = token_server(|_, _, _| {
        (
            400,
            json!({"error": "invalid_grant", "error_description": "token revoked"}),
        )
    })
    .await;
    create_secret(
        &e,
        json!({"name": "grok", "host": "localhost", "type": "oauth-xai", "value": json!({
            "access_token": "xai-at-secret", "refresh_token": "xai-rt-secret",
            "expires_at": "2020-01-01T00:00:00Z", "token_endpoint": format!("{xai_url}/oauth2/token"),
        }).to_string()}),
    )
    .await;
    allow(&e, json!({"client": "oauth-1", "host": "localhost", "ports": [port], "secret": "grok", "paths": ["/xai"]})).await;

    // GitHub App: installation found from the repository in the path.
    let (gh_url, gh_calls) = token_server(|m, p, _| match (m, p) {
        ("GET", "/repos/acme/widgets/installation") => (200, json!({"id": 77})),
        ("POST", "/app/installations/77/access_tokens") => (
            201,
            json!({"token": "ghs_installation77", "expires_at": "2099-01-01T00:00:00Z"}),
        ),
        other => panic!("unexpected {other:?}"),
    })
    .await;
    let key = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/github-app-test-key.pem");
    create_secret(
        &e,
        json!({"name": "app", "host": "localhost", "type": "github-app", "value": format!(
            "app_id: 99\nprivate_key_file: {}\napi_endpoint: {gh_url}\n", key.display()
        )}),
    )
    .await;
    allow(&e, json!({"client": "oauth-1", "host": "localhost", "ports": [port], "secret": "app", "paths": ["/acme/*"]})).await;

    let mut tx = https_session(&e, true, "localhost", port, &token)
        .await
        .unwrap();
    let (s, v) = send_with(
        &mut tx,
        "/v1/messages",
        &[
            ("authorization", "Bearer placeholder"),
            ("x-api-key", "sk-ant-placeholder"),
            ("anthropic-beta", "fine-grained-tool-streaming-2025-05-14"),
        ],
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(v["headers"]["authorization"], "Bearer claude-at-1");
    assert!(v["headers"].get("x-api-key").is_none());
    assert_eq!(
        v["headers"]["anthropic-beta"],
        "fine-grained-tool-streaming-2025-05-14,oauth-2025-04-20"
    );
    assert_eq!(claude_calls.load(Ordering::SeqCst), 1);

    let (s, v) = send_with(&mut tx, "/backend-api/codex/responses", &[]).await;
    assert_eq!(s, 200);
    assert_eq!(v["headers"]["authorization"], "Bearer codex-at");
    assert_eq!(v["headers"]["chatgpt-account-id"], "acct-1");

    let (s, v) = send_with(
        &mut tx,
        "/acme/widgets.git/info/refs?service=git-upload-pack",
        &[],
    )
    .await;
    assert_eq!(s, 200);
    assert_eq!(
        v["headers"]["authorization"],
        format!("Basic {}", B64.encode("x-access-token:ghs_installation77"))
    );
    let (s, _) = send_with(&mut tx, "/acme/widgets.git/git-upload-pack", &[]).await;
    assert_eq!(s, 200);
    assert_eq!(
        gh_calls.load(Ordering::SeqCst),
        2,
        "installation and token are cached"
    );

    // A failed refresh: 502 for the guest, a clear log line, no tokens.
    let hits = e.up.hits.load(Ordering::SeqCst);
    let (s, v) = send_with(&mut tx, "/xai", &[]).await;
    assert_eq!(s, 502);
    assert!(
        v.as_str().unwrap().contains("credential unavailable"),
        "{v}"
    );
    assert_eq!(
        e.up.hits.load(Ordering::SeqCst),
        hits,
        "nothing sent upstream"
    );
    let logs = log_text();
    assert!(logs.contains("reason=secret-error"));
    assert!(
        logs.lines().any(|l| l.contains("secret grok")
            && l.contains("oauth-xai token refresh failed")
            && l.contains("400 Bad Request: invalid_grant (token revoked)")),
        "{logs}"
    );
    for t in [
        "xai-at-secret",
        "xai-rt-secret",
        "claude-at-1",
        "claude-rt-1",
        "ghs_installation77",
        "codex-rt",
    ] {
        assert!(!logs.contains(t), "{t} leaked into the logs");
    }
    // The sealed state never shows the material in the clear.
    let state = std::fs::read(e.dir.join("proxy/state.json")).unwrap();
    assert!(!String::from_utf8_lossy(&state).contains("claude-rt-1"));

    // After a restart the rotated tokens are used without another refresh.
    drop(tx);
    e.proxy.take().unwrap().shutdown().await;
    let (c, k, root) = make_ca("group-ca-oauth");
    e.group_root = root;
    e.proxy = Some(
        start(config(&e.dir, &(c, k), &e.up, Mode::Strict, &[]))
            .await
            .unwrap(),
    );
    let mut tx = https_session(&e, true, "localhost", port, &token)
        .await
        .unwrap();
    let (s, v) = send_with(&mut tx, "/v1/messages", &[]).await;
    assert_eq!(s, 200);
    assert_eq!(v["headers"]["authorization"], "Bearer claude-at-1");
    assert_eq!(v["headers"]["anthropic-beta"], "oauth-2025-04-20");
    assert_eq!(claude_calls.load(Ordering::SeqCst), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn websocket_upgrade_through_interception() {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let e = env().await;
    let port = e.up.https.port();
    let token = create_client(&e, "ws-1").await;
    create_secret(
        &e,
        json!({"name": "ws-key", "host": "localhost", "value": "sk-ws"}),
    )
    .await;
    allow(&e, json!({"client": "ws-1", "host": "localhost", "ports": [port], "secret": "ws-key", "methods": ["GET"], "paths": ["/ws"]})).await;

    let handshake = |path: &'static str| {
        let (e, token) = (&e, token.clone());
        async move {
            let (code, tunnel) = connect(
                e.p().https_addr,
                Some(&e.group_root),
                &format!("localhost:{port}"),
                Some(&token),
            )
            .await;
            assert_eq!(code, 200);
            let tls = tokio_rustls::TlsConnector::from(client_tls(&e.group_root))
                .connect(ServerName::try_from("localhost").unwrap(), tunnel.unwrap())
                .await
                .unwrap();
            let (mut tx, conn) = hyper::client::conn::http1::handshake(TokioIo::new(tls))
                .await
                .unwrap();
            tokio::spawn(conn.with_upgrades());
            let req = Request::builder()
                .uri(path)
                .header("host", "localhost")
                .header("connection", "Upgrade")
                .header("upgrade", "websocket")
                .header("sec-websocket-version", "13")
                .header("sec-websocket-key", "dGhlIHNhbXBsZSBub25jZQ==")
                .header("authorization", "Bearer placeholder")
                .body(Full::new(Bytes::new()))
                .unwrap();
            tx.ready().await.unwrap();
            tx.send_request(req).await.unwrap()
        }
    };

    let mut resp = handshake("/ws").await;
    assert_eq!(resp.status(), StatusCode::SWITCHING_PROTOCOLS);
    assert_eq!(resp.headers()["x-saw-auth"], "Bearer sk-ws");
    assert_eq!(resp.headers()["upgrade"], "websocket");
    let up = hyper::upgrade::on(&mut resp).await.unwrap();
    let mut io = TokioIo::new(up);
    io.write_all(b"ping through the proxy").await.unwrap();
    let mut buf = vec![0u8; 22];
    io.read_exact(&mut buf).await.unwrap();
    assert_eq!(&buf, b"ping through the proxy");

    // The handshake is checked against the rules like any request.
    assert_eq!(handshake("/other").await.status(), StatusCode::FORBIDDEN);
}
