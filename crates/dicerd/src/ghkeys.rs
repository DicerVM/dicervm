//! SSH public keys imported from GitHub (`https://github.com/<user>.keys`).

use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use tokio::sync::Mutex;

pub const DEFAULT_BASE_URL: &str = "https://github.com";
/// Overrides [`DEFAULT_BASE_URL`] (tests, GitHub Enterprise).
pub const BASE_URL_ENV: &str = "DICER_GITHUB_URL";
/// How long fetched keys are reused.
pub const TTL: Duration = Duration::from_secs(300);
const TIMEOUT: Duration = Duration::from_secs(10);

/// Fetches and caches users' public keys.
pub struct GithubKeys {
    base: String,
    cache: Mutex<HashMap<String, (Instant, Vec<String>)>>,
}

impl Default for GithubKeys {
    fn default() -> Self {
        Self::new(
            std::env::var(BASE_URL_ENV)
                .ok()
                .filter(|s| !s.is_empty())
                .as_deref()
                .unwrap_or(DEFAULT_BASE_URL),
        )
    }
}

/// A GitHub login: 1-39 letters, digits and single inner hyphens.
pub fn valid_user(u: &str) -> bool {
    !u.is_empty()
        && u.len() <= 39
        && !u.starts_with('-')
        && !u.ends_with('-')
        && !u.contains("--")
        && u.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

impl GithubKeys {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.trim_end_matches('/').to_string(),
            cache: Mutex::default(),
        }
    }

    /// `user`'s keys, from the cache while fresh.
    pub async fn fetch(&self, user: &str) -> anyhow::Result<Vec<String>> {
        if !valid_user(user) {
            anyhow::bail!("invalid GitHub user {user:?}");
        }
        let key = user.to_ascii_lowercase();
        let stale = match self.cache.lock().await.get(&key) {
            Some((at, keys)) if at.elapsed() < TTL => return Ok(keys.clone()),
            Some((_, keys)) => Some(keys.clone()),
            None => None,
        };
        match self.download(user).await {
            Ok(keys) => {
                self.cache
                    .lock()
                    .await
                    .insert(key, (Instant::now(), keys.clone()));
                Ok(keys)
            }
            Err(e) => match stale {
                Some(keys) => {
                    tracing::warn!("github keys {user}: {e:#}; using cached keys");
                    Ok(keys)
                }
                None => Err(e),
            },
        }
    }

    async fn download(&self, user: &str) -> anyhow::Result<Vec<String>> {
        let url = format!("{}/{user}.keys", self.base);
        let (status, body) = tokio::time::timeout(
            TIMEOUT,
            dicer_proxy::oauth::http::http()
                .get(&url)
                .header("accept", "text/plain")
                .header("user-agent", concat!("dicer/", env!("CARGO_PKG_VERSION")))
                .execute(),
        )
        .await
        .map_err(|_| anyhow::anyhow!("GET {url}: timed out"))??;
        if !status.is_success() {
            anyhow::bail!("GET {url}: {status}");
        }
        Ok(parse_keys(&String::from_utf8_lossy(&body)))
    }

    /// Keys of every user in `users`; failures are logged and skipped.
    pub async fn keys_for(&self, users: &[&str]) -> Vec<String> {
        let mut out = vec![];
        for u in users.iter().map(|u| u.trim()).filter(|u| !u.is_empty()) {
            match self.fetch(u).await {
                Ok(keys) => {
                    if keys.is_empty() {
                        tracing::warn!("github keys {u}: none found");
                    } else {
                        tracing::debug!("github keys {u}: {}", keys.len());
                    }
                    out.extend(keys);
                }
                Err(e) => tracing::warn!("github keys {u}: {e:#}"),
            }
        }
        out
    }
}

/// Key lines of an authorized_keys-style text.
pub fn parse_keys(text: &str) -> Vec<String> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(String::from)
        .collect()
}

/// Drops empty and duplicate keys, keeping the first of each. Keys are the
/// same when their type and data match (comments are ignored).
pub fn merge_keys(keys: impl IntoIterator<Item = String>) -> Vec<String> {
    let mut seen = HashSet::new();
    keys.into_iter()
        .map(|k| k.trim().to_string())
        .filter(|k| {
            let id: Vec<&str> = k.split_whitespace().take(2).collect();
            !id.is_empty() && seen.insert(id.join(" "))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{Read, Write},
        net::TcpListener,
        sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        },
    };

    /// Serves `GET /<user>.keys`: `alice` has two keys, `down` answers 500,
    /// everyone else 404. Returns the base URL and a request counter.
    fn server() -> (String, Arc<AtomicUsize>) {
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", l.local_addr().unwrap());
        let hits = Arc::new(AtomicUsize::new(0));
        let h = hits.clone();
        std::thread::spawn(move || {
            for s in l.incoming() {
                let Ok(mut s) = s else { continue };
                h.fetch_add(1, Ordering::SeqCst);
                let mut buf = [0u8; 4096];
                let n = s.read(&mut buf).unwrap_or(0);
                let req = String::from_utf8_lossy(&buf[..n]);
                let path = req.split_whitespace().nth(1).unwrap_or("").to_string();
                let (status, body) = match path.as_str() {
                    "/alice.keys" => ("200 OK", "ssh-ed25519 AAAA1\n\nssh-rsa BBBB2\n".to_string()),
                    "/down.keys" => ("500 Internal Server Error", String::new()),
                    _ => ("404 Not Found", "Not Found".to_string()),
                };
                let _ = write!(
                    s,
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        (base, hits)
    }

    #[tokio::test]
    async fn fetches_and_caches() {
        let (base, hits) = server();
        let gh = GithubKeys::new(&format!("{base}/"));
        assert_eq!(
            gh.fetch("alice").await.unwrap(),
            vec!["ssh-ed25519 AAAA1", "ssh-rsa BBBB2"]
        );
        assert_eq!(gh.fetch("Alice").await.unwrap().len(), 2);
        assert_eq!(hits.load(Ordering::SeqCst), 1, "second fetch is cached");
        assert!(gh.fetch("nobody").await.is_err());
        assert!(gh.fetch("down").await.is_err());
        assert!(gh.fetch("../etc").await.is_err());

        // A stale entry is used when the refresh fails.
        gh.cache.lock().await.insert(
            "down".into(),
            (Instant::now() - TTL, vec!["ssh-ed25519 OLD".into()]),
        );
        assert_eq!(gh.fetch("down").await.unwrap(), vec!["ssh-ed25519 OLD"]);
    }

    #[tokio::test]
    async fn failures_are_skipped() {
        let (base, _) = server();
        let gh = GithubKeys::new(&base);
        assert_eq!(
            gh.keys_for(&["nobody", "", "alice", "down"]).await,
            vec!["ssh-ed25519 AAAA1", "ssh-rsa BBBB2"]
        );
        // Nothing listens here.
        let gh = GithubKeys::new("http://127.0.0.1:1");
        assert!(gh.keys_for(&["alice"]).await.is_empty());
    }

    #[test]
    fn merge_dedupes() {
        let keys = merge_keys(
            [
                "ssh-ed25519 AAAA me@a",
                " ",
                "ssh-ed25519 AAAA other-comment",
                "ssh-rsa BBBB",
                "ssh-rsa BBBB ",
                "ssh-ed25519 CCCC",
            ]
            .map(String::from),
        );
        assert_eq!(
            keys,
            vec!["ssh-ed25519 AAAA me@a", "ssh-rsa BBBB", "ssh-ed25519 CCCC"]
        );
    }

    #[test]
    fn users() {
        for ok in ["octocat", "a", "a-b-c", "A1"] {
            assert!(valid_user(ok), "{ok}");
        }
        for bad in ["", "-a", "a-", "a--b", "a/b", "a.b", &"x".repeat(40)] {
            assert!(!valid_user(bad), "{bad}");
        }
    }
}
