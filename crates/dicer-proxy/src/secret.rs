//! Upstream credentials and how they turn into an `Authorization` header.
//!
//! Each secret type implements [`SecretKind`]. To add a type (for example an
//! OAuth credential that refreshes itself):
//!
//! 1. add a variant to [`SecretType`] and mark it supported in
//!    [`SecretType::supported`];
//! 2. implement [`SecretKind`] for it: `authorization` is async and may
//!    refresh tokens over the network first;
//! 3. construct it in [`build`]. The [`Persist`] handle passed there writes
//!    changed material (a rotated refresh token, say) back to the sealed
//!    state, and records the refresh time; it can also be moved into a
//!    background refresh task.

use crate::state::Store;
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use hyper::header::HeaderValue;
use std::sync::{Arc, Weak};

/// What a request looks like to a secret, for types that vary by request.
#[derive(Debug, Clone, Copy)]
pub struct RequestInfo<'a> {
    pub host: &'a str,
    pub port: u16,
    pub method: &'a str,
    pub path: &'a str,
}

/// A credential the proxy can inject.
#[async_trait]
pub trait SecretKind: Send + Sync {
    /// The value of the `Authorization` header for this request.
    async fn authorization(&self, req: &RequestInfo<'_>) -> anyhow::Result<HeaderValue>;
}

/// Secret type names on the wire (`type` in the admin API).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SecretType {
    Bearer,
    Basic,
    OAuthClientCredentials,
    OAuthCodex,
    OAuthClaude,
    OAuthGitHubCopilot,
    OAuthXai,
    GitHubAppUser,
    GitHubApp,
}

impl SecretType {
    pub const ALL: [SecretType; 9] = [
        Self::Bearer,
        Self::Basic,
        Self::OAuthClientCredentials,
        Self::OAuthCodex,
        Self::OAuthClaude,
        Self::OAuthGitHubCopilot,
        Self::OAuthXai,
        Self::GitHubAppUser,
        Self::GitHubApp,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Bearer => "bearer",
            Self::Basic => "basic",
            Self::OAuthClientCredentials => "oauth-client-creds",
            Self::OAuthCodex => "oauth-codex",
            Self::OAuthClaude => "oauth-claude",
            Self::OAuthGitHubCopilot => "oauth-github-copilot",
            Self::OAuthXai => "oauth-xai",
            Self::GitHubAppUser => "github-app-user",
            Self::GitHubApp => "github-app",
        }
    }

    /// Parses a wire name; empty means bearer.
    pub fn parse(s: &str) -> Option<Self> {
        if s.is_empty() {
            return Some(Self::Bearer);
        }
        Self::ALL.into_iter().find(|t| t.as_str() == s)
    }

    /// Whether this build can inject the type.
    pub fn supported(self) -> bool {
        matches!(self, Self::Bearer | Self::Basic)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum BuildError {
    #[error("unknown secret type {0:?}")]
    UnknownType(String),
    #[error("secret type {0} is not supported yet")]
    Unsupported(&'static str),
    #[error("{0}")]
    InvalidValue(String),
}

/// Writes a secret's changed material back to the proxy state.
#[derive(Clone)]
pub struct Persist {
    pub(crate) store: Weak<Store>,
    pub(crate) name: String,
}

impl Persist {
    /// Replaces the stored value and sets `refreshed_at`. Does nothing if
    /// the secret was deleted or replaced meanwhile.
    pub fn save(&self, value: String) -> anyhow::Result<()> {
        match self.store.upgrade() {
            Some(s) => s.secret_refreshed(&self.name, value),
            None => Ok(()),
        }
    }

    /// The secret's name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Builds the in-memory credential for a stored secret.
pub fn build(
    type_name: &str,
    value: &str,
    _source_file: Option<&str>,
    _persist: Persist,
) -> Result<Arc<dyn SecretKind>, BuildError> {
    let t = SecretType::parse(type_name)
        .ok_or_else(|| BuildError::UnknownType(type_name.to_string()))?;
    match t {
        SecretType::Bearer => Ok(Arc::new(Static::new(format!("Bearer {value}"))?)),
        SecretType::Basic => {
            if !value.contains(':') {
                return Err(BuildError::InvalidValue(
                    "basic secrets must be in user:pass form".into(),
                ));
            }
            Ok(Arc::new(Static::new(format!(
                "Basic {}",
                B64.encode(value.as_bytes())
            ))?))
        }
        other => Err(BuildError::Unsupported(other.as_str())),
    }
}

/// A fixed header value (bearer and basic).
struct Static(HeaderValue);

impl Static {
    fn new(v: String) -> Result<Self, BuildError> {
        let mut h = HeaderValue::from_str(&v).map_err(|_| {
            BuildError::InvalidValue("the value contains characters not allowed in a header".into())
        })?;
        h.set_sensitive(true);
        Ok(Self(h))
    }
}

#[async_trait]
impl SecretKind for Static {
    async fn authorization(&self, _: &RequestInfo<'_>) -> anyhow::Result<HeaderValue> {
        Ok(self.0.clone())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn persist() -> Persist {
        Persist {
            store: Weak::new(),
            name: "x".into(),
        }
    }

    async fn header(t: &str, v: &str) -> Result<String, BuildError> {
        let k = build(t, v, None, persist())?;
        let info = RequestInfo {
            host: "h",
            port: 443,
            method: "GET",
            path: "/",
        };
        Ok(k.authorization(&info)
            .await
            .unwrap()
            .to_str()
            .unwrap()
            .to_string())
    }

    #[tokio::test]
    async fn types() {
        assert_eq!(header("", "abc").await.unwrap(), "Bearer abc");
        assert_eq!(header("bearer", "abc").await.unwrap(), "Bearer abc");
        assert_eq!(
            header("basic", "user:pass").await.unwrap(),
            "Basic dXNlcjpwYXNz"
        );
        assert!(matches!(
            header("basic", "nocolon").await,
            Err(BuildError::InvalidValue(_))
        ));
        assert!(matches!(
            header("oauth-claude", "{}").await,
            Err(BuildError::Unsupported("oauth-claude"))
        ));
        assert!(matches!(
            header("nope", "x").await,
            Err(BuildError::UnknownType(_))
        ));
        assert!(header("bearer", "a\nb").await.is_err());
    }
}
