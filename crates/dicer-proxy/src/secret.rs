//! Upstream credentials and how they turn into request headers.
//!
//! Each secret type implements [`SecretKind`]. To add a type:
//!
//! 1. add a variant to [`SecretType`];
//! 2. implement [`SecretKind`] for it: `inject` is async and may refresh
//!    tokens over the network first (see [`crate::oauth`] for the shared
//!    refresh machinery);
//! 3. construct it in [`build`]. The [`Persist`] handle passed there writes
//!    changed material (a rotated refresh token, say) back to the sealed
//!    state, and records the refresh time; it can also be moved into a
//!    background refresh task.

use crate::oauth;
use crate::state::Store;
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use hyper::header::{HeaderName, HeaderValue};
use std::sync::{Arc, Weak};

/// What a request looks like to a secret, for types that vary by request.
#[derive(Debug, Clone, Copy)]
pub struct RequestInfo<'a> {
    pub host: &'a str,
    pub port: u16,
    pub method: &'a str,
    pub path: &'a str,
}

/// The headers a secret adds to one request.
#[derive(Debug, Clone)]
pub struct Injection {
    /// Replaces the client's `Authorization`.
    pub authorization: HeaderValue,
    /// Set, replacing what the client sent.
    pub set: Vec<(HeaderName, HeaderValue)>,
    /// Removed from the client's request.
    pub remove: Vec<HeaderName>,
    /// Comma-separated list headers that must contain the item: it is
    /// appended when the client's value lacks it, or set when absent.
    pub ensure_item: Vec<(HeaderName, &'static str)>,
}

impl Injection {
    pub fn authorization(v: HeaderValue) -> Self {
        Self {
            authorization: v,
            set: vec![],
            remove: vec![],
            ensure_item: vec![],
        }
    }
}

/// A credential the proxy can inject.
#[async_trait]
pub trait SecretKind: Send + Sync {
    /// The headers to add to this request. An error makes the proxy answer
    /// 502 without sending the request upstream.
    async fn inject(&self, req: &RequestInfo<'_>) -> anyhow::Result<Injection>;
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
        true
    }

    /// Whether the value is adopted credential material that the proxy
    /// maintains itself (refreshing or minting tokens), as opposed to a
    /// fixed header value.
    pub fn adopted(self) -> bool {
        !matches!(self, Self::Bearer | Self::Basic)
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

impl BuildError {
    pub(crate) fn invalid(msg: impl Into<String>) -> Self {
        Self::InvalidValue(msg.into())
    }
}

/// Writes a secret's changed material back to the proxy state.
#[derive(Clone)]
pub struct Persist {
    pub(crate) store: Weak<Store>,
    pub(crate) name: String,
    /// Which incarnation of the secret this handle belongs to, so that a
    /// replaced secret's leftover refresh cannot overwrite its successor.
    pub(crate) generation: u64,
}

impl Persist {
    /// A handle that persists nowhere (tests, one-off use).
    pub fn detached(name: &str) -> Self {
        Self {
            store: Weak::new(),
            name: name.to_string(),
            generation: 0,
        }
    }

    /// Replaces the stored value and sets `refreshed_at`. Does nothing if
    /// the secret was deleted or replaced meanwhile.
    pub fn save(&self, value: String) -> anyhow::Result<()> {
        match self.store.upgrade() {
            Some(s) => s.secret_refreshed(&self.name, self.generation, value),
            None => Ok(()),
        }
    }

    /// The secret's name.
    pub fn name(&self) -> &str {
        &self.name
    }
}

/// Builds the in-memory credential for a stored secret. `source_file` is
/// the file the value was read from, if any; relative paths inside the
/// value (a GitHub App key file) are resolved against its directory.
pub fn build(
    type_name: &str,
    value: &str,
    source_file: Option<&str>,
    persist: Persist,
) -> Result<Arc<dyn SecretKind>, BuildError> {
    let t = SecretType::parse(type_name)
        .ok_or_else(|| BuildError::UnknownType(type_name.to_string()))?;
    match t {
        SecretType::Bearer => Ok(Arc::new(Static::new(format!("Bearer {value}"))?)),
        SecretType::Basic => {
            if !value.contains(':') {
                return Err(BuildError::invalid(
                    "basic secrets must be in user:pass form",
                ));
            }
            Ok(Arc::new(Static::new(format!(
                "Basic {}",
                B64.encode(value.as_bytes())
            ))?))
        }
        SecretType::OAuthClaude => oauth::claude::build(value, persist),
        SecretType::OAuthCodex => oauth::codex::build(value, persist),
        SecretType::OAuthGitHubCopilot => oauth::copilot::build(value, persist),
        SecretType::OAuthXai => oauth::xai::build(value, persist),
        SecretType::OAuthClientCredentials => oauth::client_creds::build(value, persist),
        SecretType::GitHubAppUser => oauth::github_user::build(value, persist),
        SecretType::GitHubApp => oauth::github_app::build(value, source_file, persist),
    }
}

/// A sensitive header value.
pub(crate) fn header_value(v: &str) -> Result<HeaderValue, BuildError> {
    let mut h = HeaderValue::from_str(v).map_err(|_| {
        BuildError::invalid("the value contains characters not allowed in a header")
    })?;
    h.set_sensitive(true);
    Ok(h)
}

/// A fixed header value (bearer and basic).
struct Static(HeaderValue);

impl Static {
    fn new(v: String) -> Result<Self, BuildError> {
        Ok(Self(header_value(&v)?))
    }
}

#[async_trait]
impl SecretKind for Static {
    async fn inject(&self, _: &RequestInfo<'_>) -> anyhow::Result<Injection> {
        Ok(Injection::authorization(self.0.clone()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn header(t: &str, v: &str) -> Result<String, BuildError> {
        let k = build(t, v, None, Persist::detached("x"))?;
        let info = RequestInfo {
            host: "h",
            port: 443,
            method: "GET",
            path: "/",
        };
        Ok(k.inject(&info)
            .await
            .unwrap()
            .authorization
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
            Err(BuildError::InvalidValue(_))
        ));
        assert!(matches!(
            header("nope", "x").await,
            Err(BuildError::UnknownType(_))
        ));
        assert!(header("bearer", "a\nb").await.is_err());
        assert!(SecretType::ALL.iter().all(|t| t.supported()));
    }
}
