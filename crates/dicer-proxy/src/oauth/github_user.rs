//! `github-app-user`: a GitHub App user access token.
//!
//! The value is the JSON `dicer proxy oauth github-app-user` prints, or any
//! top-level JSON with `access_token`. With `refresh_token` and
//! `client_id` (and `client_secret` if the app needs it) the token is
//! renewed before `expires_at` by POSTing `grant_type=refresh_token` to
//! `token_endpoint` (default github.com's). Without refresh material the
//! token is used as is until it expires.
//!
//! Requests get `Authorization: Bearer ACCESS`.

use super::{Flow, Managed, bearer, check_url, http, parse_json, send, str_field};
use crate::secret::{BuildError, Injection, Persist, SecretKind};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::sync::Arc;

pub const TOKEN_ENDPOINT: &str = "https://github.com/login/oauth/access_token";

const T: &str = "github-app-user";

#[derive(Clone)]
pub(crate) struct State {
    doc: serde_json::Map<String, Value>,
    access: String,
    refresh: Option<String>,
    expires: Option<DateTime<Utc>>,
}

pub(crate) struct GitHubUser {
    endpoint: String,
    client_id: Option<String>,
    client_secret: Option<String>,
}

pub fn build(value: &str, persist: Persist) -> Result<Arc<dyn SecretKind>, BuildError> {
    let (flow, state) = parse(value)?;
    Ok(Managed::start(flow, state, persist))
}

fn parse(value: &str) -> Result<(GitHubUser, State), BuildError> {
    let doc = parse_json(value, T)?;
    let access = str_field(&doc, &["access_token"])
        .ok_or_else(|| BuildError::invalid(format!("{T}: access_token is required")))?;
    crate::secret::header_value(&access)?;
    let refresh = str_field(&doc, &["refresh_token"]);
    let client_id = str_field(&doc, &["client_id"]);
    if refresh.is_some() && client_id.is_none() {
        return Err(BuildError::invalid(format!(
            "{T}: client_id is required to use refresh_token"
        )));
    }
    let endpoint = str_field(&doc, &["token_endpoint"]).unwrap_or_else(|| TOKEN_ENDPOINT.into());
    check_url(T, "token_endpoint", &endpoint)?;
    Ok((
        GitHubUser {
            endpoint,
            client_id,
            client_secret: str_field(&doc, &["client_secret"]),
        },
        State {
            expires: super::time(doc.get("expires_at")),
            doc: doc.as_object().cloned().unwrap_or_default(),
            access,
            refresh,
        },
    ))
}

#[async_trait]
impl Flow for GitHubUser {
    type State = State;
    const KIND: &'static str = T;

    fn has_access(&self, _: &State) -> bool {
        true
    }
    fn expires_at(&self, s: &State) -> Option<DateTime<Utc>> {
        s.expires
    }
    fn can_refresh(&self, s: &State) -> bool {
        s.refresh.is_some() && s.expires.is_some()
    }

    async fn refresh(&self, s: &State) -> anyhow::Result<State> {
        let refresh = s.refresh.as_deref().unwrap_or_default();
        let client_id = self.client_id.as_deref().unwrap_or_default();
        let mut form = vec![
            ("client_id", client_id),
            ("grant_type", "refresh_token"),
            ("refresh_token", refresh),
        ];
        let mut secrets = vec![refresh, s.access.as_str()];
        if let Some(cs) = &self.client_secret {
            form.push(("client_secret", cs));
            secrets.push(cs);
        }
        let r = send(
            http().post(&self.endpoint).form(&form),
            "GitHub token endpoint",
            &secrets,
        )
        .await?;
        let access = str_field(&r, &["access_token"])
            .ok_or_else(|| anyhow::anyhow!("GitHub token endpoint returned no access_token"))?;
        let mut doc = s.doc.clone();
        if let Some(n) = super::seconds(r.get("refresh_token_expires_in")) {
            doc.insert(
                "refresh_token_expires_at".into(),
                json!((Utc::now() + chrono::TimeDelta::seconds(n)).to_rfc3339()),
            );
        }
        Ok(State {
            expires: super::expiry(r.get("expires_in"), &access),
            refresh: str_field(&r, &["refresh_token"]).or_else(|| s.refresh.clone()),
            access,
            doc,
        })
    }

    fn serialize(&self, s: &State) -> String {
        let mut doc = s.doc.clone();
        doc.insert("type".into(), json!(T));
        doc.insert("access_token".into(), json!(s.access));
        doc.insert("refresh_token".into(), json!(s.refresh));
        doc.insert("token_endpoint".into(), json!(self.endpoint));
        doc.insert("obtained_at".into(), json!(Utc::now().to_rfc3339()));
        match s.expires {
            Some(e) => doc.insert("expires_at".into(), json!(e.to_rfc3339())),
            None => doc.remove("expires_at"),
        };
        Value::Object(doc).to_string()
    }

    fn inject(&self, s: &State) -> anyhow::Result<Injection> {
        bearer(&s.access)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use serde_json::{Value, json};

    #[tokio::test]
    async fn static_without_refresh_material() {
        let (_d, st) = store();
        let k = create(&st, "github-app-user", r#"{"access_token":"ghu_x"}"#);
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer ghu_x");
        assert!(super::parse(r#"{"access_token":"a","refresh_token":"r"}"#).is_err());
        // Expired and nothing to refresh with.
        let v = json!({"access_token": "ghu_y", "expires_at": "2020-01-01T00:00:00Z"});
        let k = create(&st, "github-app-user", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(e.contains("expired"), "{e}");
    }

    #[tokio::test]
    async fn refreshes_with_github_semantics() {
        let m = mock(|r| {
            let p = r.params();
            assert_eq!(r.header("accept").unwrap(), "application/json");
            assert_eq!(p["client_id"], "Iv1.abc");
            assert_eq!(p["grant_type"], "refresh_token");
            if p["refresh_token"] == "ghr_bad" {
                // GitHub reports errors with 200.
                return (200, json!({"error": "bad_refresh_token", "error_description": "The refresh token passed is incorrect or expired."}));
            }
            (200, json!({"access_token": "ghu_new", "expires_in": 28800, "refresh_token": "ghr_new", "refresh_token_expires_in": 15811200, "token_type": "bearer"}))
        })
        .await;
        let (_d, st) = store();
        let v = json!({"type": "github-app-user", "client_id": "Iv1.abc", "access_token": "ghu_old", "refresh_token": "ghr_old", "token_type": "bearer", "token_endpoint": m.url, "expires_at": in_secs(30)});
        let k = create(&st, "github-app-user", &v.to_string());
        eventually(|| st.secret_value("sec").unwrap().contains("ghr_new")).await;
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer ghu_new");
        let saved: Value = serde_json::from_str(&st.secret_value("sec").unwrap()).unwrap();
        assert!(saved["refresh_token_expires_at"].is_string());
        assert_eq!(saved["client_id"], "Iv1.abc");

        let v = json!({"client_id": "Iv1.abc", "access_token": "ghu_old", "refresh_token": "ghr_bad", "token_endpoint": m.url, "expires_at": in_secs(-5)});
        let k = create(&st, "github-app-user", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(e.contains("bad_refresh_token"), "{e}");
        assert!(!e.contains("ghr_bad"));
    }
}
