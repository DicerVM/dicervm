//! `oauth-claude`: Claude Code's subscription login.
//!
//! The value is `~/.claude/.credentials.json` (`claudeAiOauth.{accessToken,
//! refreshToken, expiresAt, scopes}`, `expiresAt` in milliseconds) or the
//! same fields at the top level (camelCase or snake_case). Optional
//! top-level `token_endpoint` and `client_id` override the defaults below.
//!
//! Requests get `Authorization: Bearer ACCESS`, lose any `x-api-key` the
//! client sent (a placeholder API key would win over the bearer), and get
//! `oauth-2025-04-20` added to `anthropic-beta`, which the API requires
//! for OAuth access tokens.
//!
//! Refresh: POST JSON `{grant_type: refresh_token, refresh_token,
//! client_id}` to the token endpoint, as Claude Code does.

use super::{Flow, Managed, bearer, check_url, http, parse_json, send, str_field};
use crate::secret::{BuildError, Injection, Persist, SecretKind};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use hyper::header::HeaderName;
use serde_json::{Value, json};
use std::sync::Arc;

/// Claude Code's token endpoint (formerly console.anthropic.com).
pub const TOKEN_ENDPOINT: &str = "https://platform.claude.com/v1/oauth/token";
/// Claude Code's public OAuth client id.
pub const CLIENT_ID: &str = "9d1c250a-e61b-44d9-88ed-5944d1962f5e";
/// The beta flag the Messages API requires with OAuth access tokens.
pub const OAUTH_BETA: &str = "oauth-2025-04-20";

const T: &str = "oauth-claude";

#[derive(Clone)]
pub(crate) struct State {
    access: Option<String>,
    refresh: String,
    expires: Option<DateTime<Utc>>,
    scopes: Option<Vec<String>>,
}

pub(crate) struct Claude {
    endpoint: String,
    client_id: String,
    /// The original `claudeAiOauth` object, to keep fields we do not use.
    inner: Value,
    endpoint_override: bool,
    client_id_override: bool,
}

pub fn build(value: &str, persist: Persist) -> Result<Arc<dyn SecretKind>, BuildError> {
    let (flow, state) = parse(value)?;
    Ok(Managed::start(flow, state, persist))
}

fn parse(value: &str) -> Result<(Claude, State), BuildError> {
    let top = parse_json(value, T)?;
    let inner = top.get("claudeAiOauth").cloned().unwrap_or(top.clone());
    let refresh = str_field(&inner, &["refreshToken", "refresh_token"]).ok_or_else(|| {
        BuildError::invalid(format!(
            "{T}: no refreshToken (expected ~/.claude/.credentials.json or JSON with accessToken and refreshToken)"
        ))
    })?;
    let access = str_field(&inner, &["accessToken", "access_token"]);
    let expires = super::time(inner.get("expiresAt").or_else(|| inner.get("expires_at")));
    let scopes = inner.get("scopes").and_then(|s| match s {
        Value::Array(a) => Some(
            a.iter()
                .filter_map(Value::as_str)
                .map(str::to_string)
                .collect(),
        ),
        Value::String(s) => Some(s.split_whitespace().map(str::to_string).collect()),
        _ => None,
    });
    let endpoint = str_field(&top, &["token_endpoint"]);
    let client_id = str_field(&top, &["client_id"]);
    if let Some(e) = &endpoint {
        check_url(T, "token_endpoint", e)?;
    }
    let mut inner = inner;
    if let Some(o) = inner.as_object_mut() {
        for k in [
            "token_endpoint",
            "client_id",
            "access_token",
            "refresh_token",
            "expires_at",
        ] {
            o.remove(k);
        }
    }
    Ok((
        Claude {
            endpoint_override: endpoint.is_some(),
            client_id_override: client_id.is_some(),
            endpoint: endpoint.unwrap_or_else(|| TOKEN_ENDPOINT.into()),
            client_id: client_id.unwrap_or_else(|| CLIENT_ID.into()),
            inner,
        },
        State {
            access,
            refresh,
            expires,
            scopes,
        },
    ))
}

#[async_trait]
impl Flow for Claude {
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
            "grant_type": "refresh_token",
            "refresh_token": s.refresh,
            "client_id": self.client_id,
        });
        let r = send(
            http().post(&self.endpoint).json(&body),
            "Claude token endpoint",
            &secrets,
        )
        .await?;
        let access = str_field(&r, &["access_token"])
            .ok_or_else(|| anyhow::anyhow!("Claude token endpoint returned no access_token"))?;
        Ok(State {
            expires: super::expiry(r.get("expires_in"), &access),
            refresh: str_field(&r, &["refresh_token"]).unwrap_or_else(|| s.refresh.clone()),
            scopes: str_field(&r, &["scope"])
                .map(|x| x.split_whitespace().map(str::to_string).collect())
                .or_else(|| s.scopes.clone()),
            access: Some(access),
        })
    }

    fn serialize(&self, s: &State) -> String {
        let mut inner = self.inner.as_object().cloned().unwrap_or_default();
        inner.insert("accessToken".into(), json!(s.access));
        inner.insert("refreshToken".into(), json!(s.refresh));
        match s.expires {
            Some(e) => inner.insert("expiresAt".into(), json!(e.timestamp_millis())),
            None => inner.remove("expiresAt"),
        };
        if let Some(sc) = &s.scopes {
            inner.insert("scopes".into(), json!(sc));
        }
        let mut top = serde_json::Map::new();
        top.insert("claudeAiOauth".into(), Value::Object(inner));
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
        i.remove.push(HeaderName::from_static("x-api-key"));
        i.ensure_item
            .push((HeaderName::from_static("anthropic-beta"), OAUTH_BETA));
        Ok(i)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use serde_json::{Value, json};

    #[test]
    fn formats() {
        let (f, s) = super::parse(
            r#"{"claudeAiOauth":{"accessToken":"sk-ant-oat01-a","refreshToken":"sk-ant-ort01-r","expiresAt":1779453296000,"scopes":["user:inference","user:profile"],"subscriptionType":"max"}}"#,
        )
        .unwrap();
        assert_eq!(s.access.as_deref(), Some("sk-ant-oat01-a"));
        assert_eq!(s.refresh, "sk-ant-ort01-r");
        assert_eq!(s.expires.unwrap().timestamp(), 1779453296);
        assert_eq!(s.scopes.as_ref().unwrap().len(), 2);
        assert_eq!(f.endpoint, super::TOKEN_ENDPOINT);
        assert_eq!(f.client_id, super::CLIENT_ID);
        // Unused fields survive a save.
        let out: Value = serde_json::from_str(&super::Flow::serialize(&f, &s)).unwrap();
        assert_eq!(out["claudeAiOauth"]["subscriptionType"], "max");
        assert_eq!(out["claudeAiOauth"]["expiresAt"], 1779453296000i64);

        let (f, s) = super::parse(
            r#"{"access_token":"a","refresh_token":"r","token_endpoint":"http://127.0.0.1:1/t","client_id":"c"}"#,
        )
        .unwrap();
        assert_eq!((s.access.as_deref(), s.refresh.as_str()), (Some("a"), "r"));
        assert_eq!(
            (f.endpoint.as_str(), f.client_id.as_str()),
            ("http://127.0.0.1:1/t", "c")
        );
        assert!(s.expires.is_none());

        assert!(super::parse(r#"{"accessToken":"a"}"#).is_err());
        assert!(super::parse("not json").is_err());
        assert!(super::parse(r#"{"refreshToken":"r","token_endpoint":"file:///x"}"#).is_err());
    }

    #[tokio::test]
    async fn refreshes_before_expiry_and_persists_rotation() {
        let m = mock(|r| {
            let p = r.params();
            assert_eq!(p["grant_type"], "refresh_token");
            assert_eq!(p["client_id"], super::CLIENT_ID);
            let n = p["refresh_token"].as_str().unwrap().trim_start_matches("rt-");
            let n: u32 = n.parse().unwrap();
            (
                200,
                json!({"access_token": format!("at-{}", n + 1), "refresh_token": format!("rt-{}", n + 1), "expires_in": 28800, "scope": "user:inference"}),
            )
        })
        .await;
        let (_d, st) = store();
        // Expires within the margin: the background task refreshes at once.
        let v = json!({
            "claudeAiOauth": {"accessToken": "at-0", "refreshToken": "rt-0", "expiresAt": in_secs(60) * 1000},
            "token_endpoint": format!("{}/v1/oauth/token", m.url),
        });
        let k = create(&st, "oauth-claude", &v.to_string());
        eventually(|| st.secret_value("sec").unwrap().contains("rt-1")).await;
        let i = inject(&k).await.unwrap();
        assert_eq!(auth(&i), "Bearer at-1");
        assert_eq!(i.remove, vec!["x-api-key"]);
        assert_eq!(i.ensure_item[0].0, "anthropic-beta");
        assert_eq!(i.ensure_item[0].1, "oauth-2025-04-20");
        assert_eq!(m.count(), 1);
        assert_eq!(m.requests()[0].path, "/v1/oauth/token");
        let saved: Value = serde_json::from_str(&st.secret_value("sec").unwrap()).unwrap();
        assert_eq!(saved["claudeAiOauth"]["refreshToken"], "rt-1");
        assert_eq!(saved["claudeAiOauth"]["scopes"], json!(["user:inference"]));
        assert!(
            saved["token_endpoint"]
                .as_str()
                .unwrap()
                .starts_with("http://127.0.0.1")
        );
        let info = &st.list_secrets()[0];
        assert!(info.adopted_at.is_some() && info.refreshed_at.is_some());
    }

    #[tokio::test]
    async fn refresh_failure_is_an_error_without_tokens() {
        let m = mock(|_| {
            (
                400,
                json!({"error": "invalid_grant", "error_description": "Refresh token rt-secret-0 not found"}),
            )
        })
        .await;
        let (_d, st) = store();
        let v = json!({
            "accessToken": "at-secret-0", "refreshToken": "rt-secret-0", "expiresAt": in_secs(-10),
            "token_endpoint": m.url,
        });
        let k = create(&st, "oauth-claude", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(e.contains("400") && e.contains("invalid_grant"), "{e}");
        assert!(
            !e.contains("rt-secret-0") && !e.contains("at-secret-0"),
            "{e}"
        );
        // Nothing was saved.
        assert!(st.secret_value("sec").unwrap().contains("rt-secret-0"));
        assert!(st.list_secrets()[0].refreshed_at.is_none());
    }

    #[tokio::test]
    async fn valid_token_survives_a_failed_refresh() {
        let m = mock(|_| (500, json!({}))).await;
        let (_d, st) = store();
        let v = json!({
            "accessToken": "at-0", "refreshToken": "rt-0", "expiresAt": in_secs(120),
            "token_endpoint": m.url,
        });
        let k = create(&st, "oauth-claude", &v.to_string());
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer at-0");
    }
}
