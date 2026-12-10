//! `oauth-github-copilot`: GitHub Copilot through opencode's login.
//!
//! The value is opencode's `auth.json` (the `github-copilot` entry:
//! `{type: oauth, refresh, access, expires}`) or the same fields, or
//! `access_token`, at the top level. The GitHub token is the first of
//! `refresh`, `access`, `access_token` that looks like one (`gh?_`,
//! `github_pat_`).
//!
//! - A `gho_*` token (current opencode, and any other GitHub token but
//!   `ghu_*`) is sent as is: `Authorization: token GHO`.
//! - A legacy `ghu_*` token is exchanged at
//!   `api.github.com/copilot_internal/v2/token` for a short-lived Copilot
//!   session token, sent as `Authorization: Bearer SESSION` and renewed
//!   before its `expires_at`, as older opencode releases did. An optional
//!   top-level `token_endpoint` overrides the exchange URL.

use super::{Fixed, Flow, Managed, check_url, http, parse_json, send, str_field};
use crate::secret::{BuildError, Injection, Persist, SecretKind, header_value};
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::{Value, json};
use std::sync::Arc;

pub const EXCHANGE_ENDPOINT: &str = "https://api.github.com/copilot_internal/v2/token";

const T: &str = "oauth-github-copilot";

#[derive(Clone)]
pub(crate) struct State {
    github: String,
    session: Option<String>,
    expires: Option<DateTime<Utc>>,
}

pub(crate) struct Exchange {
    endpoint: String,
    endpoint_override: bool,
}

fn looks_like_github(t: &str) -> bool {
    ["gho_", "ghu_", "ghp_", "ghs_", "github_pat_"]
        .iter()
        .any(|p| t.starts_with(p))
}

pub fn build(value: &str, persist: Persist) -> Result<Arc<dyn SecretKind>, BuildError> {
    match parse(value)? {
        Parsed::Direct(t) => Ok(Arc::new(Fixed(Injection::authorization(header_value(
            &format!("token {t}"),
        )?)))),
        Parsed::Exchange(f, s) => Ok(Managed::start(f, s, persist)),
    }
}

enum Parsed {
    Direct(String),
    Exchange(Exchange, State),
}

fn parse(value: &str) -> Result<Parsed, BuildError> {
    let top = parse_json(value, T)?;
    let e = top
        .get("github-copilot")
        .filter(|e| e.is_object())
        .unwrap_or(&top);
    let candidates = [
        str_field(e, &["refresh"]),
        str_field(e, &["access"]),
        str_field(e, &["access_token"]),
    ];
    let github = candidates
        .iter()
        .flatten()
        .find(|t| looks_like_github(t))
        .cloned()
        .ok_or_else(|| {
            BuildError::invalid(format!(
                "{T}: no GitHub token (gho_* or ghu_*) in refresh, access or access_token (expected opencode's auth.json)"
            ))
        })?;
    header_value(&github)?;
    if !github.starts_with("ghu_") {
        return Ok(Parsed::Direct(github));
    }
    // A cached session token from opencode's legacy flow.
    let session = str_field(e, &["access"]).filter(|a| !looks_like_github(a));
    let expires = super::time(e.get("expires"));
    let endpoint = str_field(&top, &["token_endpoint"]);
    if let Some(u) = &endpoint {
        check_url(T, "token_endpoint", u)?;
    }
    Ok(Parsed::Exchange(
        Exchange {
            endpoint_override: endpoint.is_some(),
            endpoint: endpoint.unwrap_or_else(|| EXCHANGE_ENDPOINT.into()),
        },
        State {
            github,
            session: session.filter(|_| expires.is_some()),
            expires,
        },
    ))
}

#[async_trait]
impl Flow for Exchange {
    type State = State;
    const KIND: &'static str = T;

    fn has_access(&self, s: &State) -> bool {
        s.session.is_some()
    }
    fn expires_at(&self, s: &State) -> Option<DateTime<Utc>> {
        s.expires
    }
    fn can_refresh(&self, _: &State) -> bool {
        true
    }

    async fn refresh(&self, s: &State) -> anyhow::Result<State> {
        let mut secrets = vec![s.github.as_str()];
        if let Some(a) = &s.session {
            secrets.push(a);
        }
        let r = send(
            http()
                .get(&self.endpoint)
                .header("authorization", format!("token {}", s.github))
                .header("editor-version", "vscode/1.99.3")
                .header("editor-plugin-version", "copilot-chat/0.26.7")
                .header("user-agent", "GitHubCopilotChat/0.26.7"),
            "Copilot token exchange",
            &secrets,
        )
        .await?;
        let token = str_field(&r, &["token"])
            .ok_or_else(|| anyhow::anyhow!("Copilot token exchange returned no token"))?;
        let expires = super::time(r.get("expires_at")).or_else(|| {
            super::seconds(r.get("refresh_in"))
                .map(|n| Utc::now() + chrono::TimeDelta::seconds(n) + super::MARGIN)
        });
        Ok(State {
            github: s.github.clone(),
            session: Some(token),
            expires,
        })
    }

    fn serialize(&self, s: &State) -> String {
        let mut top = serde_json::Map::new();
        top.insert(
            "github-copilot".into(),
            json!({
                "type": "oauth",
                "refresh": s.github,
                "access": s.session,
                "expires": s.expires.map(|e| e.timestamp_millis()).unwrap_or(0),
            }),
        );
        if self.endpoint_override {
            top.insert("token_endpoint".into(), json!(self.endpoint));
        }
        Value::Object(top).to_string()
    }

    fn inject(&self, s: &State) -> anyhow::Result<Injection> {
        super::bearer(s.session.as_deref().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::super::testutil::*;
    use serde_json::{Value, json};

    #[tokio::test]
    async fn gho_is_sent_directly() {
        let (_d, st) = store();
        let v = r#"{"github-copilot":{"type":"oauth","refresh":"gho_abc","access":"gho_abc","expires":0},"anthropic":{"type":"api","key":"x"}}"#;
        let k = create(&st, "oauth-github-copilot", v);
        assert_eq!(auth(&inject(&k).await.unwrap()), "token gho_abc");
        let k = create(&st, "oauth-github-copilot", r#"{"access_token":"gho_min"}"#);
        assert_eq!(auth(&inject(&k).await.unwrap()), "token gho_min");
        assert!(super::parse(r#"{"github-copilot":{"refresh":"nope"}}"#).is_err());
    }

    #[tokio::test]
    async fn ghu_is_exchanged_and_renewed() {
        let m = mock(|r| {
            assert_eq!(r.header("authorization").unwrap(), "token ghu_legacy");
            assert!(r.header("editor-version").is_some());
            (200, json!({"token": "tid=session;exp=1", "expires_at": in_secs(1800), "refresh_in": 1500}))
        })
        .await;
        let (_d, st) = store();
        // A cached session about to expire: renewed in the background.
        let v = json!({
            "github-copilot": {"type": "oauth", "refresh": "ghu_legacy", "access": "tid=old", "expires": in_secs(10) * 1000},
            "token_endpoint": format!("{}/copilot_internal/v2/token", m.url),
        });
        let k = create(&st, "oauth-github-copilot", &v.to_string());
        eventually(|| m.count() == 1).await;
        eventually(|| st.secret_value("sec").unwrap().contains("tid=session")).await;
        assert_eq!(auth(&inject(&k).await.unwrap()), "Bearer tid=session;exp=1");
        assert_eq!(m.requests()[0].method, "GET");
        let saved: Value = serde_json::from_str(&st.secret_value("sec").unwrap()).unwrap();
        assert_eq!(saved["github-copilot"]["refresh"], "ghu_legacy");
        assert_eq!(m.count(), 1);
    }

    #[tokio::test]
    async fn exchange_failure() {
        let m = mock(|_| (401, json!({"message": "Bad credentials"}))).await;
        let (_d, st) = store();
        let v = json!({"refresh": "ghu_legacy_secret", "token_endpoint": m.url});
        let k = create(&st, "oauth-github-copilot", &v.to_string());
        let e = format!("{:#}", inject(&k).await.unwrap_err());
        assert!(e.contains("401") && e.contains("Bad credentials"), "{e}");
        assert!(!e.contains("ghu_legacy_secret"));
    }
}
