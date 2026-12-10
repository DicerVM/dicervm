//! Adopted credentials: OAuth tokens and GitHub App keys that the proxy
//! holds on the host, injects into matching requests and keeps fresh.
//!
//! Most types follow the same pattern, implemented once by [`Managed`]: a
//! [`Flow`] knows how to parse the adopted material, when its access token
//! expires, how to get a new one and how to write the result back. Tokens
//! are refreshed in a background task [`MARGIN`] before they expire, and
//! again on demand if a request finds the token due. A refreshed value
//! (with a rotated refresh token, say) is written to the sealed state
//! through [`Persist`].
//!
//! Errors and log lines never contain token material: token endpoint
//! errors are reduced to the status and the OAuth `error` fields, with any
//! known secret redacted.

pub mod claude;
pub mod client_creds;
pub mod codex;
pub mod copilot;
pub mod github_app;
pub mod github_user;
pub mod http;
pub mod xai;

#[cfg(test)]
pub(crate) mod testutil;

use crate::secret::{BuildError, Injection, Persist, RequestInfo, SecretKind};
use anyhow::anyhow;
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::{DateTime, Utc};
pub use http::{Req, http};
use serde_json::Value;
use std::{
    sync::{Arc, Weak},
    time::Duration,
};
use tracing::{info, warn};

/// How long before expiry a token is refreshed.
pub const MARGIN: chrono::TimeDelta = chrono::TimeDelta::minutes(5);

/// The longest a background task sleeps before looking again (so that a
/// deleted secret's task ends soon).
const MAX_SLEEP: Duration = Duration::from_secs(60);

/// Replaces every occurrence of a secret in `text`, and shortens it.
pub(crate) fn redact(text: &str, secrets: &[&str]) -> String {
    let mut t = text.to_string();
    for s in secrets {
        if s.len() >= 6 {
            t = t.replace(s, "[redacted]");
        }
    }
    let t: String = t.chars().filter(|c| !c.is_control()).collect();
    if t.chars().count() > 200 {
        format!("{}...", t.chars().take(200).collect::<String>())
    } else {
        t
    }
}

/// A credential endpoint answered with a non-2xx status.
#[derive(Debug, thiserror::Error)]
#[error("{msg}")]
pub(crate) struct StatusError {
    pub status: u16,
    msg: String,
}

/// The HTTP status of a failed [`send`], if it got that far.
pub(crate) fn status_of(e: &anyhow::Error) -> Option<u16> {
    e.downcast_ref::<StatusError>().map(|s| s.status)
}

/// Sends a request to a token (or other credential) endpoint and returns
/// its JSON body. A non-2xx status, or an OAuth `error` in a 2xx body (as
/// GitHub sends), is an error naming `what`, the status and the OAuth error
/// fields, with `secrets` redacted.
pub(crate) async fn send(req: Req, what: &str, secrets: &[&str]) -> anyhow::Result<Value> {
    let (status, body) = req
        .execute()
        .await
        .map_err(|e| anyhow!("{what}: {}", redact(&format!("{e:#}"), secrets)))?;
    let json: Option<Value> = serde_json::from_slice(&body).ok();
    let oauth_error = json.as_ref().and_then(|j| {
        let code = j.get("error")?;
        let code = match code {
            Value::String(s) => s.clone(),
            Value::Object(o) => o
                .get("message")
                .or_else(|| o.get("type"))
                .and_then(Value::as_str)
                .unwrap_or("error")
                .to_string(),
            _ => return None,
        };
        let desc = j
            .get("error_description")
            .or_else(|| j.get("message"))
            .and_then(Value::as_str)
            .map(|d| format!(" ({d})"))
            .unwrap_or_default();
        Some(redact(&format!("{code}{desc}"), secrets))
    });
    if !status.is_success() {
        let detail = oauth_error
            .or_else(|| {
                json.as_ref()
                    .and_then(|j| j.get("message"))
                    .and_then(Value::as_str)
                    .map(|m| redact(m, secrets))
            })
            .map(|d| format!(": {d}"))
            .unwrap_or_default();
        return Err(StatusError {
            status: status.as_u16(),
            msg: format!("{what} returned {status}{detail}"),
        }
        .into());
    }
    if let Some(e) = oauth_error {
        anyhow::bail!("{what} returned an error: {e}");
    }
    json.ok_or_else(|| anyhow!("{what} returned {status} with a body that is not JSON"))
}

/// A string field of a JSON object, if present and not empty.
pub(crate) fn str_field(v: &Value, names: &[&str]) -> Option<String> {
    names
        .iter()
        .filter_map(|n| v.get(*n))
        .filter_map(Value::as_str)
        .map(str::trim)
        .find(|s| !s.is_empty())
        .map(str::to_string)
}

/// A number of seconds, given as a JSON number or numeric string.
pub(crate) fn seconds(v: Option<&Value>) -> Option<i64> {
    match v? {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

/// A point in time given as RFC 3339, or Unix seconds or milliseconds
/// (numbers above 10^11 are taken as milliseconds).
pub(crate) fn time(v: Option<&Value>) -> Option<DateTime<Utc>> {
    match v? {
        Value::String(s) => {
            let s = s.trim();
            if let Ok(t) = DateTime::parse_from_rfc3339(s) {
                return Some(t.with_timezone(&Utc));
            }
            unix(s.parse().ok()?)
        }
        Value::Number(n) => unix(n.as_i64().or_else(|| n.as_f64().map(|f| f as i64))?),
        _ => None,
    }
}

fn unix(n: i64) -> Option<DateTime<Utc>> {
    if n <= 0 {
        return None;
    }
    if n > 100_000_000_000 {
        DateTime::from_timestamp_millis(n)
    } else {
        DateTime::from_timestamp(n, 0)
    }
}

/// The claims of a JWT, without verifying it.
pub(crate) fn jwt_claims(token: &str) -> Option<Value> {
    let mut parts = token.split('.');
    let (_, payload, _) = (parts.next()?, parts.next()?, parts.next()?);
    let raw = URL_SAFE_NO_PAD.decode(payload.trim_end_matches('=')).ok()?;
    serde_json::from_slice(&raw).ok()
}

/// The `exp` of a JWT access token, if it is one.
pub(crate) fn jwt_exp(token: &str) -> Option<DateTime<Utc>> {
    time(jwt_claims(token)?.get("exp"))
}

/// Expiry from an `expires_in` field, else from the token if it is a JWT.
pub(crate) fn expiry(expires_in: Option<&Value>, access: &str) -> Option<DateTime<Utc>> {
    match seconds(expires_in) {
        Some(n) if n > 0 => Some(Utc::now() + chrono::TimeDelta::seconds(n)),
        _ => jwt_exp(access),
    }
}

/// Parses a JSON value, or fails with a message naming the type.
pub(crate) fn parse_json(value: &str, type_name: &str) -> Result<Value, BuildError> {
    let v: Value = serde_json::from_str(value)
        .map_err(|e| BuildError::invalid(format!("{type_name}: the value is not JSON: {e}")))?;
    if !v.is_object() {
        return Err(BuildError::invalid(format!(
            "{type_name}: the value must be a JSON object"
        )));
    }
    Ok(v)
}

/// Fails when an endpoint URL is not http(s).
pub(crate) fn check_url(type_name: &str, field: &str, url: &str) -> Result<(), BuildError> {
    match url::Url::parse(url) {
        Ok(u) if matches!(u.scheme(), "http" | "https") && u.host().is_some() => Ok(()),
        _ => Err(BuildError::invalid(format!(
            "{type_name}: {field} {url:?} is not an http(s) URL"
        ))),
    }
}

pub(crate) fn bearer(token: &str) -> anyhow::Result<Injection> {
    Ok(Injection::authorization(
        crate::secret::header_value(&format!("Bearer {token}"))
            .map_err(|_| anyhow!("the access token is not a valid header value"))?,
    ))
}

/// How a credential type gets and renews its tokens.
#[async_trait]
pub(crate) trait Flow: Send + Sync + 'static {
    /// Everything the flow needs, including the current access token.
    type State: Clone + Send + Sync + 'static;
    /// The secret type, for log lines.
    const KIND: &'static str;

    /// Whether there is an access token at all.
    fn has_access(&self, s: &Self::State) -> bool;
    /// When the access token stops working; None when unknown.
    fn expires_at(&self, s: &Self::State) -> Option<DateTime<Utc>>;
    /// Whether a new access token can be obtained.
    fn can_refresh(&self, s: &Self::State) -> bool;
    /// Gets a new access token (and possibly a new refresh token).
    async fn refresh(&self, s: &Self::State) -> anyhow::Result<Self::State>;
    /// The secret value to store after a refresh.
    fn serialize(&self, s: &Self::State) -> String;
    /// The headers for a request.
    fn inject(&self, s: &Self::State) -> anyhow::Result<Injection>;
}

/// A credential that refreshes itself; see the module docs.
pub(crate) struct Managed<F: Flow> {
    flow: F,
    state: tokio::sync::Mutex<F::State>,
    persist: Persist,
}

impl<F: Flow> Managed<F> {
    /// Wraps adopted material and, inside a Tokio runtime, starts its
    /// background refresh task. The task ends when the credential is
    /// dropped (the secret was deleted or replaced).
    pub(crate) fn start(flow: F, state: F::State, persist: Persist) -> Arc<Self> {
        let m = Arc::new(Self {
            flow,
            state: tokio::sync::Mutex::new(state),
            persist,
        });
        if let Ok(h) = tokio::runtime::Handle::try_current() {
            h.spawn(background(Arc::downgrade(&m)));
        }
        m
    }

    fn name(&self) -> &str {
        self.persist.name()
    }

    /// When the next refresh should happen; None when it never can.
    fn due(&self, s: &F::State) -> Option<DateTime<Utc>> {
        if !self.flow.can_refresh(s) {
            return None;
        }
        if !self.flow.has_access(s) {
            return Some(DateTime::<Utc>::MIN_UTC);
        }
        self.flow.expires_at(s).map(|e| e - MARGIN)
    }

    /// Refreshes, stores the result and logs either way.
    async fn refresh_locked(&self, s: &mut F::State) -> anyhow::Result<()> {
        match self.flow.refresh(s).await {
            Ok(new) => {
                *s = new;
                let until = self
                    .flow
                    .expires_at(s)
                    .map(|e| format!(", valid until {}", e.format("%Y-%m-%dT%H:%M:%SZ")))
                    .unwrap_or_default();
                info!("secret {}: refreshed {} token{until}", self.name(), F::KIND);
                if let Err(e) = self.persist.save(self.flow.serialize(s)) {
                    warn!(
                        "secret {}: saving the refreshed token failed: {e:#}",
                        self.name()
                    );
                }
                Ok(())
            }
            Err(e) => {
                warn!(
                    "secret {}: {} token refresh failed: {e:#}",
                    self.name(),
                    F::KIND
                );
                Err(e.context("token refresh failed"))
            }
        }
    }

    /// The state with a usable access token, refreshing first if due.
    async fn current(&self) -> anyhow::Result<F::State> {
        let mut g = self.state.lock().await;
        let now = Utc::now();
        if self.due(&g).is_some_and(|d| d <= now)
            && let Err(e) = self.refresh_locked(&mut g).await
        {
            let still_valid =
                self.flow.has_access(&g) && self.flow.expires_at(&g).is_none_or(|x| x > now);
            if !still_valid {
                return Err(e);
            }
        }
        if !self.flow.has_access(&g) {
            anyhow::bail!("no access token and no way to get one");
        }
        if self.flow.expires_at(&g).is_some_and(|x| x <= now) {
            anyhow::bail!("the access token has expired and cannot be refreshed");
        }
        Ok(g.clone())
    }
}

#[async_trait]
impl<F: Flow> SecretKind for Managed<F> {
    async fn inject(&self, _req: &RequestInfo<'_>) -> anyhow::Result<Injection> {
        let s = self.current().await?;
        self.flow.inject(&s)
    }
}

fn backoff(failures: u32) -> Duration {
    let secs = 15u64.saturating_mul(1 << failures.min(6));
    Duration::from_secs(secs.min(600))
}

async fn background<F: Flow>(m: Weak<Managed<F>>) {
    let mut failures = 0u32;
    loop {
        let wait = {
            let Some(m) = m.upgrade() else { return };
            let g = m.state.lock().await;
            let Some(due) = m.due(&g) else { return };
            (due - Utc::now()).to_std().unwrap_or(Duration::ZERO)
        };
        if !wait.is_zero() {
            tokio::time::sleep(wait.min(MAX_SLEEP)).await;
            continue;
        }
        let ok = {
            let Some(m) = m.upgrade() else { return };
            let mut g = m.state.lock().await;
            // A request may have refreshed meanwhile.
            if m.due(&g).is_some_and(|d| d <= Utc::now()) {
                m.refresh_locked(&mut g).await.is_ok()
            } else {
                true
            }
        };
        if ok {
            failures = 0;
        } else {
            failures += 1;
            let mut left = backoff(failures);
            while !left.is_zero() {
                let step = left.min(MAX_SLEEP);
                tokio::time::sleep(step).await;
                left -= step;
                if m.strong_count() == 0 {
                    return;
                }
            }
        }
    }
}

/// A credential with nothing to refresh.
pub(crate) struct Fixed(pub(crate) Injection);

#[async_trait]
impl SecretKind for Fixed {
    async fn inject(&self, _req: &RequestInfo<'_>) -> anyhow::Result<Injection> {
        Ok(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn times() {
        let t = time(Some(&json!("2026-05-22T12:34:56Z"))).unwrap();
        assert_eq!(t.timestamp(), 1779453296);
        assert_eq!(time(Some(&json!(1779453296))).unwrap(), t);
        assert_eq!(time(Some(&json!(1779453296000i64))).unwrap(), t);
        assert_eq!(time(Some(&json!("1779453296"))).unwrap(), t);
        assert!(time(Some(&json!(0))).is_none());
        assert!(time(None).is_none());
        let jwt = format!(
            "x.{}.y",
            URL_SAFE_NO_PAD.encode(json!({"exp": 1779453296}).to_string())
        );
        assert_eq!(jwt_exp(&jwt).unwrap(), t);
        assert!(jwt_exp("opaque").is_none());
    }

    #[test]
    fn redaction() {
        assert_eq!(
            redact("bad token secret-123\n", &["secret-123"]),
            "bad token [redacted]"
        );
        assert_eq!(redact(&"a".repeat(300), &[]).len(), 203);
    }

    #[test]
    fn backoff_grows_and_caps() {
        assert_eq!(backoff(1), Duration::from_secs(30));
        assert_eq!(backoff(2), Duration::from_secs(60));
        assert_eq!(backoff(20), Duration::from_secs(600));
    }
}
