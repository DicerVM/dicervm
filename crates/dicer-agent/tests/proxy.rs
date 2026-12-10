//! The guest proxy helper against a small in-test CONNECT proxy (TLS
//! listener, Basic auth, CONNECT passthrough to mapped backends) and a fake
//! DNS-over-HTTPS server.

use base64::Engine;
use bytes::Bytes;
use dicer_agent::proxy::{
    self,
    config::{DohUrl, ProxyConfig, Tunnel},
    dns::Doh,
    upstream::{Upstream, client_config, read_head},
};
use http_body_util::{BodyExt, Full};
use hyper_util::rt::TokioIo;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer};
use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UdpSocket};
use tokio_rustls::TlsAcceptor;

const TOKEN: &str = "t0ken";

struct Pki {
    ca_pem: String,
    ca_der: CertificateDer<'static>,
    issuer: rcgen::Issuer<'static, rcgen::KeyPair>,
}

impl Pki {
    fn new() -> Self {
        let key = rcgen::KeyPair::generate().unwrap();
        let mut params = rcgen::CertificateParams::new(Vec::<String>::new()).unwrap();
        params.is_ca = rcgen::IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        params
            .distinguished_name
            .push(rcgen::DnType::CommonName, "test CA");
        let cert = params.self_signed(&key).unwrap();
        Pki {
            ca_pem: cert.pem(),
            ca_der: cert.der().clone(),
            issuer: rcgen::Issuer::new(params, key),
        }
    }

    fn acceptor(&self, name: &str) -> TlsAcceptor {
        let key = rcgen::KeyPair::generate().unwrap();
        let params = rcgen::CertificateParams::new(vec![name.to_string()]).unwrap();
        let cert = params.signed_by(&key, &self.issuer).unwrap();
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.serialize_der()));
        #[allow(deprecated)]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let cfg = rustls::ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert.der().clone()], key)
            .unwrap();
        TlsAcceptor::from(Arc::new(cfg))
    }

    fn client(&self) -> Arc<rustls::ClientConfig> {
        let mut roots = rustls::RootCertStore::empty();
        roots.add(self.ca_der.clone()).unwrap();
        client_config(roots)
    }
}

/// The in-test proxy: CONNECT targets it saw, and where it sends them.
#[derive(Clone, Default)]
struct TestProxy {
    seen: Arc<Mutex<Vec<String>>>,
    routes: Arc<Mutex<HashMap<String, SocketAddr>>>,
}

impl TestProxy {
    async fn start(pki: &Pki) -> (Self, SocketAddr) {
        let p = TestProxy::default();
        let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        let acceptor = pki.acceptor("127.0.0.1");
        let p2 = p.clone();
        tokio::spawn(async move {
            loop {
                let (s, _) = l.accept().await.unwrap();
                let (acceptor, p) = (acceptor.clone(), p2.clone());
                tokio::spawn(async move {
                    let Ok(mut s) = acceptor.accept(s).await else {
                        return;
                    };
                    let head = read_head(&mut s).await.unwrap();
                    let target = head
                        .lines()
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .nth(1)
                        .unwrap()
                        .to_string();
                    let want = format!(
                        "proxy-authorization: basic {}",
                        base64::engine::general_purpose::STANDARD.encode(format!("proxy:{TOKEN}"))
                    )
                    .to_lowercase();
                    if !head.to_lowercase().contains(&want) {
                        s.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n")
                            .await
                            .unwrap();
                        return;
                    }
                    p.seen.lock().unwrap().push(target.clone());
                    let dest = p.routes.lock().unwrap().get(&target).copied();
                    let dest = match dest.or_else(|| target.parse().ok()) {
                        Some(d) => d,
                        None => {
                            let _ = s.write_all(b"HTTP/1.1 403 Forbidden\r\n\r\n").await;
                            return;
                        }
                    };
                    let mut up = TcpStream::connect(dest).await.unwrap();
                    s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                        .await
                        .unwrap();
                    let _ = tokio::io::copy_bidirectional(&mut s, &mut up).await;
                });
            }
        });
        (p, addr)
    }

    fn route(&self, target: &str, to: SocketAddr) {
        self.routes.lock().unwrap().insert(target.into(), to);
    }

    fn seen(&self) -> Vec<String> {
        self.seen.lock().unwrap().clone()
    }
}

/// Echoes, after sending `banner` first (if any).
async fn echo_server(banner: &'static [u8]) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    tokio::spawn(async move {
        loop {
            let (mut s, _) = l.accept().await.unwrap();
            tokio::spawn(async move {
                s.write_all(banner).await.unwrap();
                let (mut r, mut w) = s.split();
                let _ = tokio::io::copy(&mut r, &mut w).await;
                let _ = w.shutdown().await;
            });
        }
    });
    addr
}

/// A DoH server answering every A query with 1.2.3.4 on `/dns-query`.
async fn doh_server(pki: &Pki) -> SocketAddr {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = l.local_addr().unwrap();
    let acceptor = pki.acceptor("doh.test");
    tokio::spawn(async move {
        loop {
            let (s, _) = l.accept().await.unwrap();
            let acceptor = acceptor.clone();
            tokio::spawn(async move {
                let Ok(s) = acceptor.accept(s).await else {
                    return;
                };
                let svc = hyper::service::service_fn(
                    |req: hyper::Request<hyper::body::Incoming>| async move {
                        let ok = req.uri().path() == "/dns-query"
                            && req.method() == hyper::Method::POST
                            && req.headers()["content-type"] == "application/dns-message";
                        let q = req.into_body().collect().await.unwrap().to_bytes();
                        let resp = if ok {
                            let mut a = q.to_vec();
                            a[0] ^= 0xff; // a different ID: the stub must fix it
                            a[2] |= 0x80;
                            a[7] = 1;
                            a[10] = 0;
                            a[11] = 0;
                            let end = question_end(&a);
                            a.truncate(end);
                            a.extend_from_slice(&[
                                0xc0, 12, 0, 1, 0, 1, 0, 0, 0, 60, 0, 4, 1, 2, 3, 4,
                            ]);
                            hyper::Response::new(Full::new(Bytes::from(a)))
                        } else {
                            let mut r = hyper::Response::new(Full::new(Bytes::from_static(b"no")));
                            *r.status_mut() = hyper::StatusCode::NOT_FOUND;
                            r
                        };
                        Ok::<_, std::convert::Infallible>(resp)
                    },
                );
                let _ = hyper::server::conn::http1::Builder::new()
                    .serve_connection(TokioIo::new(s), svc)
                    .await;
            });
        }
    });
    addr
}

fn question_end(m: &[u8]) -> usize {
    let mut i = 12;
    while m[i] != 0 {
        i += 1 + m[i] as usize;
    }
    i + 5
}

fn query(id: u16, name: &str) -> Vec<u8> {
    let mut q = id.to_be_bytes().to_vec();
    q.extend_from_slice(&[0x01, 0x00, 0, 1, 0, 0, 0, 0, 0, 0]);
    for label in name.split('.') {
        q.push(label.len() as u8);
        q.extend_from_slice(label.as_bytes());
    }
    q.extend_from_slice(&[0, 0, 1, 0, 1]);
    q
}

struct Env {
    pki: Pki,
    proxy: TestProxy,
    proxy_addr: SocketAddr,
    up: Arc<Upstream>,
    echo: SocketAddr,
    banner: SocketAddr,
}

async fn env() -> Env {
    let pki = Pki::new();
    let (proxy, proxy_addr) = TestProxy::start(&pki).await;
    let echo = echo_server(b"").await;
    let banner = echo_server(b"SSH-2.0-test\r\n").await;
    proxy.route("echo.test:7", echo);
    proxy.route("echo.test:80", echo);
    proxy.route("banner.test:22", banner);
    let up = Arc::new(Upstream::new(proxy_addr, TOKEN, pki.client()));
    Env {
        pki,
        proxy,
        proxy_addr,
        up,
        echo,
        banner,
    }
}

async fn roundtrip<S: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(s: &mut S, msg: &[u8]) {
    s.write_all(msg).await.unwrap();
    let mut buf = vec![0u8; msg.len()];
    tokio::time::timeout(Duration::from_secs(5), s.read_exact(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(buf, msg);
}

#[tokio::test]
async fn connect_through_the_proxy() {
    let e = env().await;
    let mut s = e.up.connect("echo.test:7").await.unwrap();
    roundtrip(&mut s, b"hello").await;
    assert_eq!(e.proxy.seen(), ["echo.test:7"]);

    // A server that speaks first: its banner must survive the CONNECT reply.
    let mut s = e.up.connect("banner.test:22").await.unwrap();
    let mut banner = [0u8; 14];
    s.read_exact(&mut banner).await.unwrap();
    assert_eq!(&banner, b"SSH-2.0-test\r\n");

    let bad = Upstream::new(e.proxy_addr, "wrong", e.pki.client());
    let err = bad.connect("echo.test:7").await.unwrap_err().to_string();
    assert!(err.contains("407"), "{err}");
    let err =
        e.up.connect("nowhere.test:1")
            .await
            .unwrap_err()
            .to_string();
    assert!(err.contains("403"), "{err}");

    // The proxy's certificate must chain to a trusted CA.
    let other = Pki::new();
    let untrusted = Upstream::new(e.proxy_addr, TOKEN, other.client());
    assert!(untrusted.connect("echo.test:7").await.is_err());
}

#[tokio::test]
async fn tunnels_serve_and_reconcile() {
    let e = env().await;
    let free = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let listen = free.local_addr().unwrap();
    drop(free);
    let mut t = proxy::Tunnels::default();
    let want = vec![Tunnel {
        name: "ssh".into(),
        listen,
        dest: "banner.test:22".into(),
    }];
    t.reconcile(&want, &e.up).await;
    t.reconcile(&want, &e.up).await;
    assert_eq!(t.names(), ["ssh"]);
    let mut c = TcpStream::connect(listen).await.unwrap();
    let mut banner = [0u8; 14];
    c.read_exact(&mut banner).await.unwrap();
    roundtrip(&mut c, b"ping").await;

    // Pointing it elsewhere restarts it.
    let want = vec![Tunnel {
        dest: "echo.test:7".into(),
        ..want[0].clone()
    }];
    t.reconcile(&want, &e.up).await;
    let mut c = TcpStream::connect(listen).await.unwrap();
    roundtrip(&mut c, b"pong").await;

    t.reconcile(&[], &e.up).await;
    assert!(t.names().is_empty());
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(TcpStream::connect(listen).await.is_err());
}

/// A redirected connection: `client` talks to `orig`, the helper gets the
/// other end.
async fn transparent(e: &Env, orig: SocketAddr) -> TcpStream {
    let l = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let client = TcpStream::connect(l.local_addr().unwrap()).await.unwrap();
    let (server, _) = l.accept().await.unwrap();
    let up = e.up.clone();
    tokio::spawn(async move { proxy::handle_transparent(server, orig, &up).await });
    client
}

#[tokio::test]
async fn transparent_uses_host_sni_or_ip() {
    let e = env().await;
    // HTTP: the Host header names the target; the port is the original one.
    let mut c = transparent(&e, "10.9.9.9:80".parse().unwrap()).await;
    let req = b"GET / HTTP/1.1\r\nHost: Echo.Test\r\n\r\n";
    roundtrip(&mut c, req).await;
    assert_eq!(e.proxy.seen(), ["echo.test:80"]);

    // TLS: the SNI.
    e.proxy.route("echo.test:443", e.echo);
    let c = transparent(&e, "10.9.9.9:443".parse().unwrap()).await;
    let name = rustls::pki_types::ServerName::try_from("echo.test").unwrap();
    let tls = tokio_rustls::TlsConnector::from(e.pki.client());
    // The echo server is no TLS server: only the CONNECT matters here.
    let _ = tokio::time::timeout(Duration::from_secs(2), tls.connect(name, c)).await;
    assert_eq!(e.proxy.seen()[1], "echo.test:443");

    // Nothing to sniff (the server speaks first): the original IP.
    let mut c = transparent(&e, e.banner).await;
    let mut banner = [0u8; 14];
    tokio::time::timeout(Duration::from_secs(5), c.read_exact(&mut banner))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(&banner, b"SSH-2.0-test\r\n");
    assert_eq!(e.proxy.seen()[2], e.banner.to_string());
}

#[tokio::test]
async fn control_socket_connect() {
    let e = env().await;
    let dir = tempfile::tempdir().unwrap();
    let sock = dir.path().join("helper.sock");
    let l = tokio::net::UnixListener::bind(&sock).unwrap();
    tokio::spawn(proxy::serve_control(l, e.up.clone()));
    let mut s = proxy::control_connect(&sock, "echo.test:7").await.unwrap();
    roundtrip(&mut s, b"via the helper").await;
    let err = proxy::control_connect(&sock, "nowhere.test:9")
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("403"), "{err}");
    assert!(proxy::control_connect(&sock, "bad host:1").await.is_err());
}

#[tokio::test]
async fn connect_command_over_stdio() {
    let e = env().await;
    let dir = tempfile::tempdir().unwrap();
    let ca = dir.path().join("ca.crt");
    std::fs::write(&ca, &e.pki.ca_pem).unwrap();
    let cfg = ProxyConfig {
        proxy_ip: e.proxy_addr.ip(),
        https_port: e.proxy_addr.port(),
        token: TOKEN.into(),
        ca_file: ca,
        ..Default::default()
    };
    let path = dir.path().join("proxy.json");
    cfg.save(&path).unwrap();
    let mut child = tokio::process::Command::new(env!("CARGO_BIN_EXE_dicer-agent"))
        .args(["proxy", "connect", "echo.test:7"])
        .env("DICER_PROXY_CONFIG", &path)
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    stdin.write_all(b"over stdio\n").await.unwrap();
    drop(stdin);
    let out = tokio::time::timeout(Duration::from_secs(10), child.wait_with_output())
        .await
        .unwrap()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(out.stdout, b"over stdio\n");

    // `tunnel list` reads the same file.
    let out = std::process::Command::new(env!("CARGO_BIN_EXE_dicer-agent"))
        .args(["proxy", "tunnel", "list", "--json"])
        .env("DICER_PROXY_CONFIG", &path)
        .output()
        .unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout).trim(), "[]");
}

#[tokio::test]
async fn dns_stub_forwards_over_doh() {
    let e = env().await;
    let doh_addr = doh_server(&e.pki).await;
    e.proxy.route("doh.test:443", doh_addr);
    let url = |path: &str| DohUrl {
        host: "doh.test".into(),
        port: 443,
        path: path.into(),
    };
    let doh = Arc::new(Doh::new((*e.up).clone(), url("/dns-query")));

    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let udp_addr = udp.local_addr().unwrap();
    tokio::spawn(proxy::dns::serve_udp(udp, doh.clone()));
    let tcp = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let tcp_addr = tcp.local_addr().unwrap();
    tokio::spawn(proxy::dns::serve_tcp(tcp, doh.clone()));

    let client = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    for id in [0x1234u16, 0x4321] {
        client
            .send_to(&query(id, "example.com"), udp_addr)
            .await
            .unwrap();
        let mut buf = [0u8; 512];
        let (n, _) = tokio::time::timeout(Duration::from_secs(10), client.recv_from(&mut buf))
            .await
            .unwrap()
            .unwrap();
        let r = &buf[..n];
        assert_eq!(u16::from_be_bytes([r[0], r[1]]), id);
        assert_eq!(r[2] & 0x80, 0x80);
        assert_eq!(&r[n - 4..], &[1, 2, 3, 4]);
    }
    // One DoH connection, reused.
    assert_eq!(
        e.proxy
            .seen()
            .iter()
            .filter(|t| *t == "doh.test:443")
            .count(),
        1
    );

    let mut s = TcpStream::connect(tcp_addr).await.unwrap();
    let q = query(7, "example.org");
    let mut msg = (q.len() as u16).to_be_bytes().to_vec();
    msg.extend_from_slice(&q);
    s.write_all(&msg).await.unwrap();
    let len = s.read_u16().await.unwrap() as usize;
    let mut r = vec![0u8; len];
    s.read_exact(&mut r).await.unwrap();
    assert_eq!(&r[..2], &[0, 7]);
    assert_eq!(&r[len - 4..], &[1, 2, 3, 4]);

    // A failing upstream gives SERVFAIL.
    let bad = Doh::new((*e.up).clone(), url("/nope"));
    let err = bad
        .query(&query(1, "x.test"))
        .await
        .unwrap_err()
        .to_string();
    assert!(err.contains("404"), "{err}");
    let bad = Arc::new(bad);
    let udp = UdpSocket::bind("127.0.0.1:0").await.unwrap();
    let addr = udp.local_addr().unwrap();
    tokio::spawn(proxy::dns::serve_udp(udp, bad));
    client.send_to(&query(9, "x.test"), addr).await.unwrap();
    let mut buf = [0u8; 512];
    let (n, _) = tokio::time::timeout(Duration::from_secs(10), client.recv_from(&mut buf))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(buf[3] & 0x0f, 2);
    assert_eq!(n, query(9, "x.test").len());
}
