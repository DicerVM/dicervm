//! A small HTTP/1.1 client for token endpoints, on the same hyper and
//! rustls (ring) stack as the proxy's upstream connections.

use anyhow::{Context, anyhow};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use bytes::Bytes;
use http_body_util::{BodyExt, Full, Limited};
use hyper::{
    Method, Request, StatusCode,
    header::{self, HeaderName, HeaderValue},
};
use hyper_rustls::HttpsConnector;
use hyper_util::{
    client::legacy::{Client, connect::HttpConnector},
    rt::TokioExecutor,
};
use serde_json::Value;
use std::{sync::OnceLock, time::Duration};

const TIMEOUT: Duration = Duration::from_secs(30);
const MAX_BODY: usize = 1 << 20;

pub struct Http {
    client: Client<HttpsConnector<HttpConnector>, Full<Bytes>>,
}

/// The client for token endpoints: system roots, no proxy from the
/// environment, 30 s timeout per request.
pub fn http() -> &'static Http {
    static C: OnceLock<Http> = OnceLock::new();
    C.get_or_init(|| {
        let tls = crate::tls::upstream_client_config(None).unwrap_or_else(|e| {
            tracing::warn!("token endpoints: {e:#}");
            rustls::ClientConfig::builder_with_provider(crate::tls::provider())
                .with_safe_default_protocol_versions()
                .expect("default TLS versions")
                .with_root_certificates(rustls::RootCertStore::empty())
                .with_no_client_auth()
        });
        let mut http = HttpConnector::new();
        http.enforce_http(false);
        http.set_connect_timeout(Some(Duration::from_secs(10)));
        let conn = hyper_rustls::HttpsConnectorBuilder::new()
            .with_tls_config(tls)
            .https_or_http()
            .enable_http1()
            .wrap_connector(http);
        Http {
            client: Client::builder(TokioExecutor::new())
                .pool_idle_timeout(Duration::from_secs(30))
                .build(conn),
        }
    })
}

impl Http {
    pub fn get(&self, url: impl Into<String>) -> Req {
        Req::new(Method::GET, url.into())
    }
    pub fn post(&self, url: impl Into<String>) -> Req {
        Req::new(Method::POST, url.into())
    }
}

/// A request being built.
pub struct Req {
    method: Method,
    url: String,
    headers: Vec<(HeaderName, String)>,
    body: Bytes,
}

impl Req {
    fn new(method: Method, url: String) -> Self {
        Self {
            method,
            url,
            headers: vec![],
            body: Bytes::new(),
        }
    }

    pub fn header(mut self, name: &'static str, value: impl Into<String>) -> Self {
        self.headers
            .push((HeaderName::from_static(name), value.into()));
        self
    }

    pub fn bearer_auth(self, token: &str) -> Self {
        self.header("authorization", format!("Bearer {token}"))
    }

    pub fn basic_auth(self, user: &str, pass: &str) -> Self {
        self.header(
            "authorization",
            format!("Basic {}", B64.encode(format!("{user}:{pass}"))),
        )
    }

    pub fn json(mut self, v: &Value) -> Self {
        self.body = Bytes::from(v.to_string());
        self.header("content-type", "application/json")
    }

    pub fn form(mut self, pairs: &[(&str, &str)]) -> Self {
        let mut s = form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            s.append_pair(k, v);
        }
        self.body = Bytes::from(s.finish());
        self.header("content-type", "application/x-www-form-urlencoded")
    }

    fn has(&self, name: &str) -> bool {
        self.headers.iter().any(|(n, _)| n == name)
    }

    /// Sends the request; returns the status and the body (at most 1 MiB).
    /// Errors never contain header values.
    pub async fn execute(mut self) -> anyhow::Result<(StatusCode, Bytes)> {
        if !self.has("accept") {
            self = self.header("accept", "application/json");
        }
        if !self.has("user-agent") {
            self = self.header(
                "user-agent",
                concat!("dicer-proxy/", env!("CARGO_PKG_VERSION")),
            );
        }
        let uri: hyper::Uri = self.url.parse().context("invalid URL")?;
        let mut b = Request::builder().method(self.method).uri(uri);
        for (n, v) in self.headers {
            let mut v =
                HeaderValue::from_str(&v).map_err(|_| anyhow!("invalid {n} header value"))?;
            if n == header::AUTHORIZATION {
                v.set_sensitive(true);
            }
            b = b.header(n, v);
        }
        let req = b.body(Full::new(self.body))?;
        let client = &http().client;
        tokio::time::timeout(TIMEOUT, async move {
            let res = client.request(req).await.map_err(|e| {
                let mut msg = e.to_string();
                let mut src = std::error::Error::source(&e);
                while let Some(s) = src {
                    msg.push_str(&format!(": {s}"));
                    src = s.source();
                }
                anyhow!(msg)
            })?;
            let status = res.status();
            let body = Limited::new(res.into_body(), MAX_BODY)
                .collect()
                .await
                .map_err(|e| anyhow!("reading the response: {e}"))?
                .to_bytes();
            Ok((status, body))
        })
        .await
        .map_err(|_| anyhow!("timed out after {}s", TIMEOUT.as_secs()))?
    }
}
