//! `oauth-client-creds`: the OAuth 2.0 client credentials grant.
//!
//! The value is JSON with `token_endpoint`, `client_id`, `client_secret`
//! and optionally `scope` (a string, or a list joined with spaces) and
//! `audience`. The proxy gets a token as soon as the secret is created,
//! caches it in memory and gets a new one before it expires. Requests get
//! `Authorization: Bearer ACCESS`.
//!
//! The client authenticates with HTTP Basic first (RFC 6749 2.3.1); if the
//! endpoint answers 400 or 401 it retries with the credentials in the form
//! body and keeps using whichever worked, like Go's x/oauth2.

use super::{Flow, Managed, bearer, check_url, http, parse_json, send, str_field};
use crate::secret::{BuildError, Injection, Persist, SecretKind};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const T: &str = "oauth-client-creds";

const AUTO: u8 = 0;
const HEADER: u8 = 1;
const BODY: u8 = 2;

#[derive(Clone, Default)]
pub(crate) struct State {
    access: Option<String>,
    expires: Option<DateTime<Utc>>,
}

pub(crate) struct ClientCreds {
    value: String,
    endpoint: String,
    client_id: String,
    client_secret: String,
    scope: Option<String>,
    audience: Option<String>,
    style: AtomicU8,
}

pub fn build(value: &str, persist: Persist) -> Result<Arc<dyn SecretKind>, BuildError> {
    Ok(Managed::start(parse(value)?, State::default(), persist))
}

fn parse(value: &str) -> Result<ClientCreds, BuildError> {
    let v = parse_json(value, T)?;
    let need = |k: &str| {
        str_field(&v, &[k]).ok_or_else(|| BuildError::invalid(format!("{T}: {k} is required")))
    };
    let endpoint = need("token_endpoint")?;
    check_url(T, "token_endpoint", &endpoint)?;
    let scope = match v.get("scope") {
        Some(Value::Array(a)) => Some(
            a.iter()
                .filter_map(Value::as_str)
                .collect::<Vec<_>>()
                .join(" "),
        ),
        _ => str_field(&v, &["scope"]),
    }
    .filter(|s| !s.is_empty());
    Ok(ClientCreds {
        value: value.to_string(),
        client_id: need("client_id")?,
        client_secret: need("client_secret")?,
        endpoint,
        scope,
        audience: str_field(&v, &["audience"]),
        style: AtomicU8::new(AUTO),
    })
}

/// RFC 6749 2.3.1: Basic credentials are form-urlencoded first.
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

impl ClientCreds {
    async fn request(&self, style: u8) -> anyhow::Result<Value> {
        let mut form: Vec<(&str, &str)> = vec![("grant_type", "client_credentials")];
        if let Some(s) = &self.scope {
            form.push(("scope", s));
        }
        if let Some(a) = &self.audience {
            form.push(("audience", a));
        }
        let mut req = http().post(&self.endpoint);
        if style == BODY {
            form.push(("client_id", &self.client_id));
            form.push(("client_secret", &self.client_secret));
        } else {
            req = req.basic_auth(
                &form_encode(&self.client_id),
                &form_encode(&self.client_secret),
            );
        }
        send(
            req.form(&form),
            "client credentials token endpoint",
            &[&self.client_secret],
        )
        .await
    }
}

#[async_trait]
impl Flow for ClientCreds {
    type State = State;
    const KIND: &'static str = T;

    fn has_access(&self, s: &State) -> bool {
        s.access.is_some()
    }
    fn expires_at(&self, s: &State) -> Option<DateTime<Utc>> {
        s.expires
    }
    fn can_refresh(&self, _: &State) -> bool {
        true
    }

    async fn refresh(&self, _: &State) -> anyhow::Result<State> {
        let r = match self.style.load(Ordering::Relaxed) {
            AUTO => match self.request(HEADER).await {
                Ok(r) => {
                    self.style.store(HEADER, Ordering::Relaxed);
                    r
                }
                Err(e) if matches!(super::status_of(&e), Some(400 | 401)) => {
                    let r = self.request(BODY).await?;
                    self.style.store(BODY, Ordering::Relaxed);
                    r
                }
                Err(e) => return Err(e),
            },
            s => self.request(s).await?,
        };
        let access = str_field(&r, &["access_token"])
            .ok_or_else(|| anyhow::anyhow!("token endpoint returned no access_token"))?;
        Ok(State {
            expires: super::expiry(r.get("expires_in"), &access),
            access: Some(access),
        })
    }

    fn serialize(&self, _: &State) -> String {
        self.value.clone()
    }

    fn inject(&self, s: &State) -> anyhow::Result<Injection> {
        bearer(s.access.as_deref().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use base64::{Engine, engine::general_purpose::STANDARD as B64};
    use serde_json::json;
    use std::sync::atomic::{AtomicU32, Ordering};

    #[test]
    fn formats() {
        assert!(super::parse(r#"{"token_endpoint":"https://x/t","client_id":"a"}"#).is_err());
        let c = super::parse(
            r#"{"token_endpoint":"https://x/t","client_id":"a","client_secret":"b","scope":["s1","s2"]}"#,
        )
        .unwrap();
        assert_eq!(c.scope.as_deref(), Some("s1 s2"));
        assert_eq!(super::form_encode("a b/c"), "a+b%2Fc");
    }

    #[tokio::test]
    async fn obtains_and_renews_with_basic_auth() {
        let n = std::sync::Arc::new(AtomicU32::new(0));
        let n2 = n.clone();
        let m = mock(move |r| {
            assert_eq!(
                r.header("authorization").unwrap(),
                format!("Basic {}", B64.encode("my+id:s%3Ecret"))
            );
            let p = r.params();
            assert_eq!(p["grant_type"], "client_credentials");
            assert_eq!(p["scope"], "read write");
            let i = n2.fetch_add(1, Ordering::SeqCst);
            // The first token is already inside the refresh margin.
            let exp = if i == 0 { 60 } else { 3600 };
            (200, json!({"access_token": format!("cc-{i}"), "token_type": "Bearer", "expires_in": exp}))
        })
        .await;
        let (_d, st) = store();
        let v = json!({"token_endpoint": m.url, "client_id": "my id", "client_secret": "s>cret", "scope": "read write"});
        let k = create(&st, "oauth-client-creds", &v.to_string());
        eventually(|| n.load(Ordering::SeqCst) >= 2).await;
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer cc-1");
        assert_eq!(n.load(Ordering::SeqCst), 2);
        assert!(st.list_secrets()[0].refreshed_at.is_some());
        // The stored value is unchanged.
        assert_eq!(st.secret_value("sec").unwrap(), v.to_string());
    }

    #[tokio::test]
    async fn falls_back_to_body_credentials() {
        let m = mock(|r| {
            if r.header("authorization").is_some() {
                return (401, json!({"error": "invalid_client"}));
            }
            let p = r.params();
            assert_eq!(
                (p["client_id"].as_str(), p["client_secret"].as_str()),
                (Some("id"), Some("sec"))
            );
            (
                200,
                json!({"access_token": "body-token", "expires_in": 3600}),
            )
        })
        .await;
        let (_d, st) = store();
        let v = json!({"token_endpoint": m.url, "client_id": "id", "client_secret": "sec"});
        let k = create(&st, "oauth-client-creds", &v.to_string());
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer body-token");
    }

    #[tokio::test]
    async fn failure() {
        let m = mock(|_| {
            (
                403,
                json!({"error": "unauthorized_client", "error_description": "client is disabled"}),
            )
        })
        .await;
        let (_d, st) = store();
        let v = json!({"token_endpoint": m.url, "client_id": "id", "client_secret": "topsecret"});
        let k = create(&st, "oauth-client-creds", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(e.contains("403") && e.contains("client is disabled"), "{e}");
        assert!(!e.contains("topsecret"));
    }
}
