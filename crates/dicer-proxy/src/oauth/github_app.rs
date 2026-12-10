//! `github-app`: GitHub App installation tokens for git over HTTPS.
//!
//! The value is YAML or JSON:
//!
//! ```yaml
//! app_id: 12345
//! private_key_file: /etc/dicer/github-app.pem   # or private_key: |
//! api_endpoint: https://api.github.com          # optional
//! installation_id: 678                          # optional
//! ```
//!
//! With `private_key_file` only the path is stored; the key is read when a
//! token is minted, so it can be rotated on disk. A relative path is
//! resolved against the directory of the file the value came from.
//!
//! For each request the proxy signs an RS256 app JWT, finds the
//! installation for the repository owner in the request path
//! (`/OWNER/REPO(.git)/...`, or `/repos/OWNER/REPO/...` on the API host)
//! unless `installation_id` is set, mints an installation token and sends
//! `Authorization: Basic base64(x-access-token:TOKEN)`. Installations are
//! cached per owner and tokens per installation until five minutes before
//! they expire.

use super::{check_url, http, send, str_field};
use crate::secret::{BuildError, Injection, Persist, RequestInfo, SecretKind, header_value};
use anyhow::{Context, anyhow};
use async_trait::async_trait;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use chrono::{DateTime, Utc};
use jsonwebtoken::{Algorithm, EncodingKey, Header};
use serde_json::Value;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Mutex;
use tracing::info;

pub const API_ENDPOINT: &str = "https://api.github.com";

const T: &str = "github-app";

enum Key {
    File(PathBuf),
    Inline(String),
}

pub(crate) struct GitHubApp {
    app_id: String,
    key: Key,
    api: String,
    installation_id: Option<u64>,
    value: String,
    persist: Persist,
    installations: Mutex<HashMap<String, u64>>,
    tokens: Mutex<HashMap<u64, (String, DateTime<Utc>)>>,
}

pub fn build(
    value: &str,
    source_file: Option<&str>,
    persist: Persist,
) -> Result<Arc<dyn SecretKind>, BuildError> {
    Ok(Arc::new(parse(value, source_file, persist)?))
}

fn parse(
    value: &str,
    source_file: Option<&str>,
    persist: Persist,
) -> Result<GitHubApp, BuildError> {
    let v: Value = serde_norway::from_str(value)
        .map_err(|e| BuildError::invalid(format!("{T}: the value is not YAML or JSON: {e}")))?;
    if !v.is_object() {
        return Err(BuildError::invalid(format!(
            "{T}: the value must be a mapping with app_id and private_key_file or private_key"
        )));
    }
    let app_id = match v.get("app_id") {
        Some(Value::Number(n)) => n.to_string(),
        Some(Value::String(s)) if !s.trim().is_empty() => s.trim().to_string(),
        _ => return Err(BuildError::invalid(format!("{T}: app_id is required"))),
    };
    let key = match (
        str_field(&v, &["private_key_file"]),
        str_field(&v, &["private_key"]),
    ) {
        (Some(_), Some(_)) => {
            return Err(BuildError::invalid(format!(
                "{T}: give private_key_file or private_key, not both"
            )));
        }
        (Some(f), None) => {
            let p = PathBuf::from(&f);
            let p = match (
                p.is_relative(),
                source_file.and_then(|s| Path::new(s).parent()),
            ) {
                (true, Some(dir)) => dir.join(p),
                _ => p,
            };
            Key::File(p)
        }
        (None, Some(k)) => Key::Inline(k),
        (None, None) => {
            return Err(BuildError::invalid(format!(
                "{T}: private_key_file or private_key is required"
            )));
        }
    };
    let api = str_field(&v, &["api_endpoint"])
        .unwrap_or_else(|| API_ENDPOINT.into())
        .trim_end_matches('/')
        .to_string();
    check_url(T, "api_endpoint", &api)?;
    let installation_id = match v.get("installation_id") {
        None | Some(Value::Null) => None,
        Some(x) => Some(
            super::seconds(Some(x))
                .and_then(|n| u64::try_from(n).ok())
                .ok_or_else(|| BuildError::invalid(format!("{T}: invalid installation_id")))?,
        ),
    };
    let app = GitHubApp {
        app_id,
        key,
        api,
        installation_id,
        value: value.to_string(),
        persist,
        installations: Mutex::default(),
        tokens: Mutex::default(),
    };
    app.encoding_key()
        .map_err(|e| BuildError::invalid(format!("{T}: {e:#}")))?;
    Ok(app)
}

/// `OWNER` and, if present, `REPO` from a git or API path.
fn owner_repo(path: &str) -> Option<(String, Option<String>)> {
    let mut segs = path.trim_start_matches('/').split('/');
    let mut first = segs.next()?;
    if first == "repos" {
        first = segs.next()?;
    }
    let valid = |s: &str| {
        !s.is_empty()
            && s.len() <= 100
            && s.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    };
    if !valid(first) || first.starts_with('.') {
        return None;
    }
    let repo = segs
        .next()
        .map(|r| r.trim_end_matches(".git"))
        .filter(|r| valid(r) && !r.starts_with('.'))
        .map(str::to_string);
    Some((first.to_string(), repo))
}

impl GitHubApp {
    fn encoding_key(&self) -> anyhow::Result<EncodingKey> {
        let pem = match &self.key {
            Key::Inline(k) => k.clone(),
            Key::File(p) => std::fs::read_to_string(p)
                .with_context(|| format!("read private_key_file {}", p.display()))?,
        };
        EncodingKey::from_rsa_pem(pem.as_bytes()).context("the private key is not an RSA PEM key")
    }

    fn jwt(&self) -> anyhow::Result<String> {
        let now = Utc::now().timestamp();
        let claims = serde_json::json!({"iat": now - 60, "exp": now + 540, "iss": self.app_id});
        jsonwebtoken::encode(
            &Header::new(Algorithm::RS256),
            &claims,
            &self.encoding_key()?,
        )
        .context("sign the app JWT")
    }

    fn api_get(&self, path: &str, jwt: &str) -> super::Req {
        gh(http().get(format!("{}{path}", self.api)), jwt)
    }

    async fn installation(&self, owner: &str, repo: Option<&str>) -> anyhow::Result<u64> {
        if let Some(id) = self.installation_id {
            return Ok(id);
        }
        let key = owner.to_ascii_lowercase();
        if let Some(id) = self.installations.lock().await.get(&key) {
            return Ok(*id);
        }
        let jwt = self.jwt()?;
        let path = match repo {
            Some(r) => format!("/repos/{owner}/{r}/installation"),
            None => format!("/users/{owner}/installation"),
        };
        let r = send(
            self.api_get(&path, &jwt),
            "GitHub installation lookup",
            &[&jwt],
        )
        .await
        .map_err(|e| match super::status_of(&e) {
            Some(404) => anyhow!("the GitHub App is not installed for {owner}"),
            _ => e,
        })?;
        let id = r
            .get("id")
            .and_then(Value::as_u64)
            .ok_or_else(|| anyhow!("GitHub installation lookup returned no id"))?;
        self.installations.lock().await.insert(key, id);
        Ok(id)
    }

    async fn token(&self, installation: u64) -> anyhow::Result<String> {
        let mut tokens = self.tokens.lock().await;
        if let Some((t, exp)) = tokens.get(&installation)
            && *exp - super::MARGIN > Utc::now()
        {
            return Ok(t.clone());
        }
        let jwt = self.jwt()?;
        let r = send(
            gh(
                http().post(format!(
                    "{}/app/installations/{installation}/access_tokens",
                    self.api
                )),
                &jwt,
            ),
            "GitHub installation token endpoint",
            &[&jwt],
        )
        .await?;
        let token = str_field(&r, &["token"])
            .ok_or_else(|| anyhow!("GitHub installation token endpoint returned no token"))?;
        let exp = super::time(r.get("expires_at"))
            .unwrap_or_else(|| Utc::now() + chrono::TimeDelta::hours(1));
        info!(
            "secret {}: minted {T} installation token for installation {installation}, valid until {}",
            self.persist.name(),
            exp.format("%Y-%m-%dT%H:%M:%SZ")
        );
        // Records refreshed_at; the value itself does not change.
        if let Err(e) = self.persist.save(self.value.clone()) {
            tracing::warn!("secret {}: {e:#}", self.persist.name());
        }
        tokens.insert(installation, (token.clone(), exp));
        Ok(token)
    }
}

fn gh(req: super::Req, jwt: &str) -> super::Req {
    req.bearer_auth(jwt)
        .header("accept", "application/vnd.github+json")
        .header("x-github-api-version", "2022-11-28")
}

#[async_trait]
impl SecretKind for GitHubApp {
    async fn inject(&self, req: &RequestInfo<'_>) -> anyhow::Result<Injection> {
        let installation = match self.installation_id {
            Some(id) => id,
            None => {
                let (owner, repo) = owner_repo(req.path).ok_or_else(|| {
                    anyhow!(
                        "cannot tell the repository owner from path {:?}; set installation_id",
                        req.path
                    )
                })?;
                self.installation(&owner, repo.as_deref()).await?
            }
        };
        let token = self.token(installation).await?;
        let basic = B64.encode(format!("x-access-token:{token}"));
        Ok(Injection::authorization(
            header_value(&format!("Basic {basic}"))
                .map_err(|_| anyhow!("the installation token is not a valid header value"))?,
        ))
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::testutil::*;
    use super::*;
    use serde_json::json;

    /// A 2048-bit RSA key (PKCS#1), generated for these tests only.
    pub(crate) fn test_key() -> String {
        std::fs::read_to_string(
            Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/github-app-test-key.pem"),
        )
        .unwrap()
    }

    #[test]
    fn paths() {
        assert_eq!(
            owner_repo("/DicerVM/dicervm.git/info/refs"),
            Some(("DicerVM".into(), Some("dicervm".into())))
        );
        assert_eq!(
            owner_repo("/repos/o/r/pulls"),
            Some(("o".into(), Some("r".into())))
        );
        assert_eq!(owner_repo("/o"), Some(("o".into(), None)));
        assert_eq!(owner_repo("/"), None);
        assert_eq!(owner_repo("/../x"), None);
    }

    #[test]
    fn formats() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join("app.pem"), test_key()).unwrap();
        let src = d.path().join("app.yaml");
        let p = Persist::detached("x");
        // Relative key file next to the value file.
        let a = parse(
            "app_id: 12345\nprivate_key_file: app.pem\n",
            Some(src.to_str().unwrap()),
            p.clone(),
        )
        .unwrap();
        assert_eq!(a.app_id, "12345");
        assert_eq!(a.api, API_ENDPOINT);
        let v = json!({"app_id": "7", "private_key": test_key(), "api_endpoint": "https://ghe.example.com/api/v3/", "installation_id": 9});
        let a = parse(&v.to_string(), None, p.clone()).unwrap();
        assert_eq!(a.api, "https://ghe.example.com/api/v3");
        assert_eq!(a.installation_id, Some(9));
        assert!(parse("app_id: 1\n", None, p.clone()).is_err());
        assert!(parse("app_id: 1\nprivate_key: nope\n", None, p.clone()).is_err());
        assert!(parse("app_id: 1\nprivate_key_file: /nonexistent.pem\n", None, p).is_err());
    }

    #[tokio::test]
    async fn mints_installation_tokens_per_owner() {
        let m = mock(|r| {
            let auth = r.header("authorization").unwrap();
            let jwt = auth.strip_prefix("Bearer ").unwrap();
            let claims = crate::oauth::jwt_claims(jwt).unwrap();
            assert_eq!(claims["iss"], "4242");
            let header: Value = serde_json::from_slice(
                &base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(jwt.split('.').next().unwrap())
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(header["alg"], "RS256");
            match (r.method.as_str(), r.path.as_str()) {
                ("GET", "/repos/acme/widgets/installation") => (200, json!({"id": 11})),
                ("GET", "/repos/nobody/x/installation") => (404, json!({"message": "Not Found"})),
                ("POST", "/app/installations/11/access_tokens") => (
                    201,
                    json!({"token": "ghs_inst11", "expires_at": (chrono::Utc::now() + chrono::TimeDelta::hours(1)).to_rfc3339()}),
                ),
                other => panic!("unexpected {other:?}"),
            }
        })
        .await;
        let d = tempfile::tempdir().unwrap();
        let key = d.path().join("k.pem");
        std::fs::write(&key, test_key()).unwrap();
        let (_d, st) = store();
        let v = format!(
            "app_id: 4242\nprivate_key_file: {}\napi_endpoint: {}\n",
            key.display(),
            m.url
        );
        let k = create(&st, "github-app", &v);
        let want = format!("Basic {}", B64.encode("x-access-token:ghs_inst11"));
        let i = k.inject(&req("/acme/widgets.git/info/refs")).await.unwrap();
        assert_eq!(auth(&i), want);
        // Cached: same owner, other repo, no new calls.
        let i = k
            .inject(&req("/ACME/other.git/git-upload-pack"))
            .await
            .unwrap();
        assert_eq!(auth(&i), want);
        assert_eq!(m.count(), 2);
        // Only the path is stored, not the key.
        let stored = st.secret_value("sec").unwrap();
        assert!(!stored.contains("PRIVATE KEY"));
        assert!(st.list_secrets()[0].refreshed_at.is_some());

        let e = format!(
            "{:#}",
            k.inject(&req("/nobody/x.git/info/refs")).await.unwrap_err()
        );
        assert!(e.contains("not installed for nobody"), "{e}");
        let e = format!("{:#}", k.inject(&req("/")).await.unwrap_err());
        assert!(e.contains("installation_id"), "{e}");
    }
}
