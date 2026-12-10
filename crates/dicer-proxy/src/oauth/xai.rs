//! `oauth-xai`: xAI (Grok) OAuth tokens.
//!
//! The value is the JSON `dicer proxy oauth xai` prints, or any top-level
//! JSON with `access_token` and `refresh_token`. Optional fields:
//! `token_endpoint` (default below), `client_id` (default: the public Grok
//! CLI client), `expires_at`, or `obtained_at` plus `expires_in`; without
//! them the expiry is the access token's `exp` if it is a JWT.
//!
//! Requests get `Authorization: Bearer ACCESS`. Refresh: POST form
//! `grant_type=refresh_token&refresh_token=..&client_id=..` to the token
//! endpoint.

use super::{Flow, Managed, bearer, check_url, http, parse_json, send, str_field};
use crate::secret::{BuildError, Injection, Persist, SecretKind};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::sync::Arc;

pub const ISSUER: &str = "https://auth.x.ai";
pub const TOKEN_ENDPOINT: &str = "https://auth.x.ai/oauth2/token";
/// The public OAuth client of xAI's Grok CLI.
pub const CLIENT_ID: &str = "b1a00492-073a-47ea-816f-4c329264a828";
pub const SCOPE: &str = "openid profile email offline_access grok-cli:access api:access";

const T: &str = "oauth-xai";

#[derive(Clone)]
pub(crate) struct State {
    doc: serde_json::Map<String, Value>,
    access: Option<String>,
    refresh: String,
    expires: Option<DateTime<Utc>>,
}

pub(crate) struct Xai {
    endpoint: String,
    client_id: String,
}

pub fn build(value: &str, persist: Persist) -> Result<Arc<dyn SecretKind>, BuildError> {
    let (flow, state) = parse(value)?;
    Ok(Managed::start(flow, state, persist))
}

fn parse(value: &str) -> Result<(Xai, State), BuildError> {
    let doc = parse_json(value, T)?;
    let refresh = str_field(&doc, &["refresh_token"])
        .ok_or_else(|| BuildError::invalid(format!("{T}: no refresh_token")))?;
    let access = str_field(&doc, &["access_token"]);
    let expires = super::time(doc.get("expires_at"))
        .or_else(|| {
            let at = super::time(doc.get("obtained_at"))?;
            let n = super::seconds(doc.get("expires_in"))?;
            Some(at + chrono::TimeDelta::seconds(n))
        })
        .or_else(|| access.as_deref().and_then(super::jwt_exp));
    let endpoint = str_field(&doc, &["token_endpoint"]).unwrap_or_else(|| TOKEN_ENDPOINT.into());
    check_url(T, "token_endpoint", &endpoint)?;
    let client_id = str_field(&doc, &["client_id"]).unwrap_or_else(|| CLIENT_ID.into());
    Ok((
        Xai {
            endpoint,
            client_id,
        },
        State {
            doc: doc.as_object().cloned().unwrap_or_default(),
            access,
            refresh,
            expires,
        },
    ))
}

#[async_trait]
impl Flow for Xai {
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

    async fn refresh(&self, s: &State) -> anyhow::Result<State> {
        let mut secrets = vec![s.refresh.as_str()];
        if let Some(a) = &s.access {
            secrets.push(a);
        }
        let r = send(
            http().post(&self.endpoint).form(&[
                ("grant_type", "refresh_token"),
                ("refresh_token", s.refresh.as_str()),
                ("client_id", self.client_id.as_str()),
            ]),
            "xAI token endpoint",
            &secrets,
        )
        .await?;
        let access = str_field(&r, &["access_token"])
            .ok_or_else(|| anyhow::anyhow!("xAI token endpoint returned no access_token"))?;
        let mut doc = s.doc.clone();
        for k in ["id_token", "token_type", "scope"] {
            if let Some(v) = r.get(k) {
                doc.insert(k.into(), v.clone());
            }
        }
        Ok(State {
            expires: super::expiry(r.get("expires_in"), &access),
            refresh: str_field(&r, &["refresh_token"]).unwrap_or_else(|| s.refresh.clone()),
            access: Some(access),
            doc,
        })
    }

    fn serialize(&self, s: &State) -> String {
        let mut doc = s.doc.clone();
        doc.insert("type".into(), json!(T));
        doc.insert("access_token".into(), json!(s.access));
        doc.insert("refresh_token".into(), json!(s.refresh));
        doc.insert("token_endpoint".into(), json!(self.endpoint));
        doc.insert("client_id".into(), json!(self.client_id));
        doc.insert("obtained_at".into(), json!(Utc::now().to_rfc3339()));
        doc.remove("expires_in");
        match s.expires {
            Some(e) => doc.insert("expires_at".into(), json!(e.to_rfc3339())),
            None => doc.remove("expires_at"),
        };
        Value::Object(doc).to_string()
    }

    fn inject(&self, s: &State) -> anyhow::Result<Injection> {
        bearer(s.access.as_deref().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use serde_json::{Value, json};

    #[test]
    fn formats() {
        let (f, s) = super::parse(
            r#"{"type":"oauth-xai","access_token":"a","refresh_token":"r","id_token":"i","token_type":"Bearer","token_endpoint":"https://auth.x.ai/oauth2/token","obtained_at":"2026-05-18T12:34:56Z","expires_in":3600}"#,
        )
        .unwrap();
        assert_eq!(f.client_id, super::CLIENT_ID);
        assert_eq!(s.expires.unwrap().to_rfc3339(), "2026-05-18T13:34:56+00:00");
        assert!(super::parse(r#"{"access_token":"a"}"#).is_err());
    }

    #[tokio::test]
    async fn refresh_rotates_and_persists() {
        let m = mock(|r| {
            let p = r.params();
            assert_eq!(p["grant_type"], "refresh_token");
            assert_eq!(p["client_id"], "my-client");
            assert_eq!(
                r.header("content-type").unwrap(),
                "application/x-www-form-urlencoded"
            );
            let next = if p["refresh_token"] == "r0" { "r1" } else { "r2" };
            (200, json!({"access_token": "a-new", "refresh_token": next, "expires_in": 21600, "token_type": "Bearer"}))
        })
        .await;
        let (_d, st) = store();
        let v = json!({"access_token": "a-old", "refresh_token": "r0", "expires_at": in_secs(100), "client_id": "my-client", "token_endpoint": format!("{}/oauth2/token", m.url)});
        let k = create(&st, "oauth-xai", &v.to_string());
        eventually(|| st.secret_value("sec").unwrap().contains("\"r1\"")).await;
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer a-new");
        let saved: Value = serde_json::from_str(&st.secret_value("sec").unwrap()).unwrap();
        assert_eq!(saved["type"], "oauth-xai");
        assert_eq!(saved["client_id"], "my-client");
        assert!(saved["expires_at"].is_string());
        assert_eq!(m.count(), 1);
    }

    #[tokio::test]
    async fn failure() {
        let m = mock(|_| (400, json!({"error": "invalid_grant"}))).await;
        let (_d, st) = store();
        let v = json!({"refresh_token": "r0", "token_endpoint": m.url});
        let k = create(&st, "oauth-xai", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(
            e.contains("token refresh failed") && e.contains("invalid_grant"),
            "{e}"
        );
    }
}
