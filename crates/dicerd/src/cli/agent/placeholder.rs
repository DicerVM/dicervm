//! Placeholder credential files for the guest. They carry the account
//! details an agent reads (ids, plan, scopes) but no usable token: the
//! egress proxy replaces the `Authorization` header with the real one.

use anyhow::{Context, bail};
use base64::Engine;
use chrono::Utc;
use serde_json::{Value, json};

/// Marker in every placeholder token.
pub const MARK: &str = "dicer-placeholder";
/// A GitHub-looking placeholder token.
pub const GITHUB_TOKEN: &str = "gho_dicerplaceholder";

/// Ten years, the lifetime claimed for placeholder tokens so agents never
/// try to refresh them.
const FAR: i64 = 10 * 365 * 24 * 3600;

fn b64(data: &[u8]) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(data)
}

fn jwt_part(token: &str, i: usize) -> Option<Value> {
    let part = token.split('.').nth(i)?;
    let raw = base64::engine::general_purpose::URL_SAFE_NO_PAD
        .decode(part.trim_end_matches('='))
        .ok()?;
    serde_json::from_slice(&raw).ok()
}

/// A JWT with the same header and claims as `token` (or empty claims when
/// it is not one), `exp` moved far ahead, and a signature that is not one.
pub fn fake_jwt(token: Option<&str>) -> String {
    let header = token
        .and_then(|t| jwt_part(t, 0))
        .unwrap_or_else(|| json!({"alg": "RS256", "typ": "JWT"}));
    let mut claims = token
        .and_then(|t| jwt_part(t, 1))
        .filter(Value::is_object)
        .unwrap_or_else(|| json!({}));
    claims["exp"] = json!(Utc::now().timestamp() + FAR);
    format!(
        "{}.{}.{}",
        b64(header.to_string().as_bytes()),
        b64(claims.to_string().as_bytes()),
        b64(MARK.as_bytes())
    )
}

fn str_at<'a>(v: &'a Value, path: &[&str]) -> Option<&'a str> {
    let mut v = v;
    for p in path {
        v = v.get(p)?;
    }
    v.as_str()
}

/// Codex's `auth.json`: claims kept, tokens replaced, refreshed "now" so
/// Codex does not try to refresh it.
pub fn codex(login: &str) -> anyhow::Result<String> {
    let v: Value = serde_json::from_str(login).context("parse the Codex auth.json")?;
    let t = v.get("tokens").filter(|t| t.is_object()).unwrap_or(&v);
    let id = str_at(t, &["id_token"]);
    let access = str_at(t, &["access_token"]);
    if str_at(t, &["refresh_token"]).is_none() {
        bail!("the Codex login has no refresh_token (log in with ChatGPT)");
    }
    let mut tokens = json!({
        "id_token": fake_jwt(id),
        "access_token": fake_jwt(access),
        "refresh_token": MARK,
    });
    if let Some(a) = str_at(t, &["account_id"]) {
        tokens["account_id"] = json!(a);
    }
    let mut out = json!({
        "OPENAI_API_KEY": null,
        "tokens": tokens,
        "last_refresh": Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Micros, true),
    });
    if let Some(m) = v.get("auth_mode") {
        out["auth_mode"] = m.clone();
    }
    Ok(serde_json::to_string_pretty(&out)? + "\n")
}

/// Claude Code's `.credentials.json` with placeholder tokens that do not
/// expire for years.
pub fn claude(login: &str) -> anyhow::Result<String> {
    let v: Value = serde_json::from_str(login).context("parse the Claude credentials")?;
    let o = v.get("claudeAiOauth").unwrap_or(&v);
    let scopes = o
        .get("scopes")
        .cloned()
        .unwrap_or_else(|| json!(["user:inference", "user:profile"]));
    let mut inner = json!({
        "accessToken": format!("sk-ant-oat01-{MARK}"),
        "refreshToken": format!("sk-ant-ort01-{MARK}"),
        "expiresAt": (Utc::now().timestamp() + FAR) * 1000,
        "scopes": scopes,
    });
    for k in ["subscriptionType", "rateLimitTier"] {
        if let Some(x) = o.get(k) {
            inner[k] = x.clone();
        }
    }
    Ok(serde_json::to_string_pretty(&json!({ "claudeAiOauth": inner }))? + "\n")
}

/// Claude Code's `~/.claude.json`: onboarding done and the account shown,
/// from the login's own `.claude.json` when there is one.
pub fn claude_state(login_state: Option<&str>) -> String {
    let mut out = json!({
        "hasCompletedOnboarding": true,
        "bypassPermissionsModeAccepted": true,
    });
    if let Some(v) = login_state.and_then(|s| serde_json::from_str::<Value>(s).ok()) {
        for k in ["oauthAccount", "lastOnboardingVersion", "userID"] {
            if let Some(x) = v.get(k) {
                out[k] = x.clone();
            }
        }
    }
    serde_json::to_string_pretty(&out).unwrap_or_default() + "\n"
}

/// opencode's `auth.json` with a GitHub Copilot entry that does not
/// expire.
pub fn opencode() -> String {
    let out = json!({
        "github-copilot": {
            "type": "oauth",
            "refresh": GITHUB_TOKEN,
            "access": GITHUB_TOKEN,
            "expires": (Utc::now().timestamp() + FAR) * 1000,
        }
    });
    serde_json::to_string_pretty(&out).unwrap_or_default() + "\n"
}

#[cfg(test)]
mod tests {
    use super::*;

    fn jwt(claims: Value) -> String {
        format!(
            "{}.{}.{}",
            b64(br#"{"alg":"RS256","kid":"k1"}"#),
            b64(claims.to_string().as_bytes()),
            b64(b"real-signature")
        )
    }

    #[test]
    fn codex_keeps_claims_and_drops_tokens() {
        let claims = json!({
            "https://api.openai.com/auth": {"chatgpt_account_id": "acc-1", "chatgpt_plan_type": "pro"},
            "exp": 1,
        });
        let login = json!({
            "auth_mode": "chatgpt",
            "tokens": {
                "id_token": jwt(claims.clone()),
                "access_token": jwt(claims),
                "refresh_token": "rt-secret",
                "account_id": "acc-1",
            },
            "last_refresh": "2020-01-01T00:00:00Z",
        })
        .to_string();
        let out = codex(&login).unwrap();
        assert!(!out.contains("rt-secret") && !out.contains(&b64(b"real-signature")));
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["auth_mode"], "chatgpt");
        assert_eq!(v["tokens"]["account_id"], "acc-1");
        let id = jwt_part(v["tokens"]["id_token"].as_str().unwrap(), 1).unwrap();
        assert_eq!(
            id["https://api.openai.com/auth"]["chatgpt_plan_type"],
            "pro"
        );
        assert!(id["exp"].as_i64().unwrap() > Utc::now().timestamp());
        assert_eq!(
            jwt_part(v["tokens"]["access_token"].as_str().unwrap(), 0).unwrap()["kid"],
            "k1"
        );
        assert!(codex(r#"{"tokens":{"access_token":"x"}}"#).is_err());
    }

    #[test]
    fn claude_placeholder() {
        let login = json!({"claudeAiOauth": {
            "accessToken": "sk-ant-oat01-real", "refreshToken": "sk-ant-ort01-real",
            "expiresAt": 1, "scopes": ["user:inference"], "subscriptionType": "max"}})
        .to_string();
        let out = claude(&login).unwrap();
        assert!(!out.contains("real"));
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["claudeAiOauth"]["subscriptionType"], "max");
        assert!(v["claudeAiOauth"]["expiresAt"].as_i64().unwrap() > Utc::now().timestamp() * 1000);
        let state = claude_state(Some(
            r#"{"oauthAccount":{"emailAddress":"a@b"},"primaryApiKey":"sk-x"}"#,
        ));
        assert!(state.contains("a@b") && !state.contains("sk-x"));
    }
}
