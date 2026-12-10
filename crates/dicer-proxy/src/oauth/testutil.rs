//! A mock HTTP server for token endpoint tests.

use crate::secret::{Injection, RequestInfo, SecretKind};
use crate::state::{NewSecret, Store};
use axum::{
    Router,
    body::Bytes,
    http::{HeaderMap, Method, StatusCode, Uri},
    response::IntoResponse,
};
use serde_json::Value;
use std::sync::{Arc, Mutex};

/// A request the mock received.
#[derive(Debug, Clone)]
pub struct Seen {
    pub method: String,
    pub path: String,
    pub headers: HeaderMap,
    pub body: String,
}

impl Seen {
    /// The body as JSON, or as a form turned into a JSON object.
    pub fn params(&self) -> Value {
        if let Ok(v) = serde_json::from_str(&self.body) {
            return v;
        }
        let mut m = serde_json::Map::new();
        for pair in self.body.split('&').filter(|p| !p.is_empty()) {
            let (k, v) = pair.split_once('=').unwrap_or((pair, ""));
            m.insert(decode(k), Value::String(decode(v)));
        }
        Value::Object(m)
    }

    pub fn header(&self, n: &str) -> Option<String> {
        self.headers.get(n).map(|v| v.to_str().unwrap().to_string())
    }
}

fn decode(s: &str) -> String {
    let s = s.replace('+', " ");
    let b = s.as_bytes();
    let mut out = vec![];
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%'
            && i + 3 <= b.len()
            && let Ok(x) = u8::from_str_radix(&s[i + 1..i + 3], 16)
        {
            out.push(x);
            i += 3;
            continue;
        }
        out.push(b[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap()
}

type Handler = dyn Fn(&Seen) -> (u16, Value) + Send + Sync;

pub struct Mock {
    pub url: String,
    pub seen: Arc<Mutex<Vec<Seen>>>,
}

impl Mock {
    pub fn requests(&self) -> Vec<Seen> {
        self.seen.lock().unwrap().clone()
    }
    pub fn count(&self) -> usize {
        self.seen.lock().unwrap().len()
    }
}

/// Starts a server on 127.0.0.1 answering every request with `f`.
pub async fn mock(f: impl Fn(&Seen) -> (u16, Value) + Send + Sync + 'static) -> Mock {
    let seen: Arc<Mutex<Vec<Seen>>> = Arc::default();
    let f: Arc<Handler> = Arc::new(f);
    let s2 = seen.clone();
    let app = Router::new().fallback(
        move |method: Method, uri: Uri, headers: HeaderMap, body: Bytes| {
            let (seen, f) = (s2.clone(), f.clone());
            async move {
                let req = Seen {
                    method: method.to_string(),
                    path: uri.to_string(),
                    headers,
                    body: String::from_utf8_lossy(&body).into_owned(),
                };
                seen.lock().unwrap().push(req.clone());
                let (status, v) = f(&req);
                (
                    StatusCode::from_u16(status).unwrap(),
                    [("content-type", "application/json")],
                    v.to_string(),
                )
                    .into_response()
            }
        },
    );
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move {
        let _ = axum::serve(l, app).await;
    });
    Mock { url, seen }
}

/// A store in a temporary directory.
pub fn store() -> (tempfile::TempDir, Arc<Store>) {
    let d = tempfile::tempdir().unwrap();
    let s = Store::open(&d.path().join("state.json"), &rand::random()).unwrap();
    (d, s)
}

/// Creates a secret in `s` and returns its built credential.
pub fn create(s: &Store, kind: &str, value: &str) -> Arc<dyn SecretKind> {
    s.create_secret(NewSecret {
        name: "sec".into(),
        host: "example.com".into(),
        kind: kind.into(),
        value: value.into(),
        source_file: None,
        force: true,
    })
    .unwrap();
    s.secret_kind("sec").unwrap()
}

pub fn req(path: &str) -> RequestInfo<'_> {
    RequestInfo {
        host: "example.com",
        port: 443,
        method: "GET",
        path,
    }
}

pub async fn inject(k: &Arc<dyn SecretKind>) -> anyhow::Result<Injection> {
    k.inject(&req("/")).await
}

pub fn auth(i: &Injection) -> String {
    i.authorization.to_str().unwrap().to_string()
}

/// Waits until `f` holds, for up to five seconds.
pub async fn eventually(mut f: impl FnMut() -> bool) {
    for _ in 0..100 {
        if f() {
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(50)).await;
    }
    panic!("condition not met in time");
}

/// Seconds since the epoch, `d` from now.
pub fn in_secs(d: i64) -> i64 {
    chrono::Utc::now().timestamp() + d
}
