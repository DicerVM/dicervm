//! `oauth-codex`: Codex's ChatGPT login.
//!
//! The value is Codex's `auth.json` (`tokens.{id_token, access_token,
//! refresh_token, account_id}`) or the same fields at the top level.
//! `account_id` may be left out when the id or access token (JWTs) carry
//! `https://api.openai.com/auth.chatgpt_account_id`. Optional top-level
//! `token_endpoint`, `client_id` and `expires_at` override the defaults;
//! otherwise the expiry is the access token's `exp`.
//!
//! Requests get `Authorization: Bearer ACCESS` and `chatgpt-account-id`.
//!
//! Refresh: POST JSON `{client_id, grant_type: refresh_token,
//! refresh_token}` to the token endpoint, as Codex does
//! (codex-rs/login/src/auth/manager.rs).

use super::{Flow, Managed, bearer, check_url, http, jwt_claims, parse_json, send, str_field};
use crate::secret::{BuildError, Injection, Persist, SecretKind, header_value};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use hyper::header::HeaderName;
use serde_json::{Value, json};
use std::sync::Arc;

pub const TOKEN_ENDPOINT: &str = "https://auth.openai.com/oauth/token";
/// Codex's public OAuth client id.
pub const CLIENT_ID: &str = "app_EMoamEEZ73f0CkXaXp7hrann";

const T: &str = "oauth-codex";

#[derive(Clone)]
pub(crate) struct State {
    access: Option<String>,
    refresh: String,
    id_token: Option<String>,
    account_id: String,
    expires: Option<DateTime<Utc>>,
}

pub(crate) struct Codex {
    endpoint: String,
    client_id: String,
    endpoint_override: bool,
    client_id_override: bool,
}

pub fn build(value: &str, persist: Persist) -> Result<Arc<dyn SecretKind>, BuildError> {
    let (flow, state) = parse(value)?;
    Ok(Managed::start(flow, state, persist))
}

/// The ChatGPT account id claim of a JWT.
fn account_claim(token: &str) -> Option<String> {
    let c = jwt_claims(token)?;
    c.get("https://api.openai.com/auth")?
        .get("chatgpt_account_id")?
        .as_str()
        .map(str::to_string)
}

fn parse(value: &str) -> Result<(Codex, State), BuildError> {
    let top = parse_json(value, T)?;
    let t = top.get("tokens").filter(|t| t.is_object()).unwrap_or(&top);
    let refresh = str_field(t, &["refresh_token"]).ok_or_else(|| {
        BuildError::invalid(format!(
            "{T}: no refresh_token (expected ~/.codex/auth.json from a ChatGPT login, or JSON with access_token, refresh_token and account_id)"
        ))
    })?;
    let access = str_field(t, &["access_token"]);
    let id_token = str_field(t, &["id_token"]);
    let account_id = str_field(t, &["account_id"])
        .or_else(|| id_token.as_deref().and_then(account_claim))
        .or_else(|| access.as_deref().and_then(account_claim))
        .ok_or_else(|| BuildError::invalid(format!("{T}: no account_id")))?;
    header_value(&account_id)?;
    let expires =
        super::time(top.get("expires_at")).or_else(|| access.as_deref().and_then(super::jwt_exp));
    let endpoint = str_field(&top, &["token_endpoint"]);
    let client_id = str_field(&top, &["client_id"]);
    if let Some(e) = &endpoint {
        check_url(T, "token_endpoint", e)?;
    }
    Ok((
        Codex {
            endpoint_override: endpoint.is_some(),
            client_id_override: client_id.is_some(),
            endpoint: endpoint.unwrap_or_else(|| TOKEN_ENDPOINT.into()),
            client_id: client_id.unwrap_or_else(|| CLIENT_ID.into()),
        },
        State {
            access,
            refresh,
            id_token,
            account_id,
            expires,
        },
    ))
}

#[async_trait]
impl Flow for Codex {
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
        let body = json!({
            "client_id": self.client_id,
            "grant_type": "refresh_token",
            "refresh_token": s.refresh,
        });
        let r = send(
            http().post(&self.endpoint).json(&body),
            "OpenAI token endpoint",
            &secrets,
        )
        .await?;
        let access = str_field(&r, &["access_token"])
            .ok_or_else(|| anyhow::anyhow!("OpenAI token endpoint returned no access_token"))?;
        let id_token = str_field(&r, &["id_token"]).or_else(|| s.id_token.clone());
        let account_id = id_token
            .as_deref()
            .and_then(account_claim)
            .or_else(|| account_claim(&access))
            .unwrap_or_else(|| s.account_id.clone());
        Ok(State {
            expires: super::expiry(r.get("expires_in"), &access),
            refresh: str_field(&r, &["refresh_token"]).unwrap_or_else(|| s.refresh.clone()),
            access: Some(access),
            id_token,
            account_id,
        })
    }

    fn serialize(&self, s: &State) -> String {
        let mut tokens = serde_json::Map::new();
        if let Some(i) = &s.id_token {
            tokens.insert("id_token".into(), json!(i));
        }
        tokens.insert("access_token".into(), json!(s.access));
        tokens.insert("refresh_token".into(), json!(s.refresh));
        tokens.insert("account_id".into(), json!(s.account_id));
        let mut top = serde_json::Map::new();
        top.insert("tokens".into(), Value::Object(tokens));
        top.insert("last_refresh".into(), json!(Utc::now().to_rfc3339()));
        if let Some(e) = s.expires {
            top.insert("expires_at".into(), json!(e.to_rfc3339()));
        }
        if self.endpoint_override {
            top.insert("token_endpoint".into(), json!(self.endpoint));
        }
        if self.client_id_override {
            top.insert("client_id".into(), json!(self.client_id));
        }
        Value::Object(top).to_string()
    }

    fn inject(&self, s: &State) -> anyhow::Result<Injection> {
        let mut i = bearer(s.access.as_deref().unwrap_or_default())?;
        i.set.push((
            HeaderName::from_static("chatgpt-account-id"),
            header_value(&s.account_id)?,
        ));
        Ok(i)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
    use serde_json::{Value, json};

    fn jwt(claims: Value) -> String {
        format!("e30.{}.sig", URL_SAFE_NO_PAD.encode(claims.to_string()))
    }

    #[test]
    fn formats() {
        let id = jwt(json!({"https://api.openai.com/auth": {"chatgpt_account_id": "acc-jwt"}}));
        let access = jwt(json!({"exp": 1779453296}));
        let v = json!({"OPENAI_API_KEY": null, "tokens": {"id_token": id, "access_token": access, "refresh_token": "rt"}, "last_refresh": "2026-01-01T00:00:00Z"});
        let (f, s) = super::parse(&v.to_string()).unwrap();
        assert_eq!(s.account_id, "acc-jwt");
        assert_eq!(s.expires.unwrap().timestamp(), 1779453296);
        assert_eq!(f.client_id, super::CLIENT_ID);
        assert_eq!(f.endpoint, super::TOKEN_ENDPOINT);

        let (_, s) =
            super::parse(r#"{"access_token":"a","refresh_token":"r","account_id":"acc"}"#).unwrap();
        assert_eq!(s.account_id, "acc");
        assert!(s.expires.is_none());
        assert!(super::parse(r#"{"access_token":"a","refresh_token":"r"}"#).is_err());
        assert!(super::parse(r#"{"OPENAI_API_KEY":"sk-x","tokens":null}"#).is_err());
    }

    #[tokio::test]
    async fn refreshes_and_injects_account_header() {
        let m = mock(|r| {
            let p = r.params();
            assert_eq!(p["client_id"], super::CLIENT_ID);
            assert_eq!(p["grant_type"], "refresh_token");
            let rt = p["refresh_token"].as_str().unwrap();
            let next = if rt == "rt-0" { "1" } else { "2" };
            (
                200,
                json!({"access_token": jwt(json!({"exp": in_secs(3600)})), "refresh_token": format!("rt-{next}"), "id_token": jwt(json!({"https://api.openai.com/auth": {"chatgpt_account_id": "acc-new"}}))}),
            )
        })
        .await;
        let (_d, st) = store();
        let v = json!({
            "tokens": {"access_token": jwt(json!({"exp": in_secs(30)})), "refresh_token": "rt-0", "account_id": "acc-old"},
            "token_endpoint": format!("{}/oauth/token", m.url),
        });
        let k = create(&st, "oauth-codex", &v.to_string());
        eventually(|| st.secret_value("sec").unwrap().contains("rt-1")).await;
        let i = inject(&k).await.unwrap();
        assert!(auth(&i).starts_with("Bearer e30."));
        assert_eq!(i.set[0].0, "chatgpt-account-id");
        assert_eq!(i.set[0].1, "acc-new");
        let saved: Value = serde_json::from_str(&st.secret_value("sec").unwrap()).unwrap();
        assert_eq!(saved["tokens"]["refresh_token"], "rt-1");
        assert_eq!(saved["tokens"]["account_id"], "acc-new");
        // The saved value builds again (proxy restart).
        let (_, s) = super::parse(&saved.to_string()).unwrap();
        assert_eq!(s.refresh, "rt-1");
        assert!(s.expires.unwrap() > chrono::Utc::now());
        assert_eq!(m.count(), 1);
    }

    #[tokio::test]
    async fn failure() {
        let m = mock(|_| (401, json!({"error": {"message": "refresh token reused", "code": "refresh_token_reused"}}))).await;
        let (_d, st) = store();
        let v = json!({"access_token": "at-x", "refresh_token": "rt-xyz123", "account_id": "a", "expires_at": in_secs(-1), "token_endpoint": m.url});
        let k = create(&st, "oauth-codex", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(
            e.contains("401") && e.contains("refresh token reused"),
            "{e}"
        );
        assert!(!e.contains("rt-xyz123"));
    }
}
