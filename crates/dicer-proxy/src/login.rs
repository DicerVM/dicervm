//! Host-side logins that produce adoptable credentials:
//! `dicer proxy oauth xai` (authorization code with PKCE and a loopback
//! callback) and `dicer proxy oauth github-app-user` (device flow).

use crate::oauth::{self, http, send, str_field};
use anyhow::{Context, anyhow, bail};
use axum::{Router, extract::Query, response::Html, routing::get};
use base64::{Engine, engine::general_purpose::URL_SAFE_NO_PAD};
use chrono::Utc;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{collections::HashMap, time::Duration};
use tokio::sync::mpsc;

/// How long a login may take.
const LOGIN_TIMEOUT: Duration = Duration::from_secs(600);

fn random_b64(n: usize) -> String {
    let b: Vec<u8> = (0..n).map(|_| rand::random::<u8>()).collect();
    URL_SAFE_NO_PAD.encode(b)
}

pub struct XaiLogin {
    /// Loopback callback port; 0 picks one (tests).
    pub port: u16,
    pub client_id: String,
    /// OIDC issuer whose discovery document names the endpoints.
    pub issuer: String,
    pub scope: String,
}

impl Default for XaiLogin {
    fn default() -> Self {
        Self {
            port: 56121,
            client_id: oauth::xai::CLIENT_ID.into(),
            issuer: oauth::xai::ISSUER.into(),
            scope: oauth::xai::SCOPE.into(),
        }
    }
}

/// An authorization code and the state it came with, if any.
fn parse_pasted(s: &str) -> Result<(String, Option<String>), String> {
    let s = s.trim();
    if s.is_empty() {
        return Err("empty input".into());
    }
    if s.starts_with("http://") || s.starts_with("https://") {
        let u = url::Url::parse(s).map_err(|e| format!("not a URL: {e}"))?;
        let q: HashMap<String, String> = u.query_pairs().into_owned().collect();
        return from_query(&q);
    }
    match s.split_once('#') {
        Some((code, state)) => Ok((code.to_string(), Some(state.to_string()))),
        None => Ok((s.to_string(), None)),
    }
}

fn from_query(q: &HashMap<String, String>) -> Result<(String, Option<String>), String> {
    if let Some(e) = q.get("error") {
        return Err(match q.get("error_description") {
            Some(d) => format!("{e}: {d}"),
            None => e.clone(),
        });
    }
    match q.get("code").filter(|c| !c.is_empty()) {
        Some(c) => Ok((c.clone(), q.get("state").cloned())),
        None => Err("no code in the callback".into()),
    }
}

/// The authorization and token endpoints from the issuer's discovery
/// document, or the usual paths under the issuer if it cannot be read.
async fn discover(issuer: &str) -> (String, String) {
    let issuer = issuer.trim_end_matches('/');
    let url = format!("{issuer}/.well-known/openid-configuration");
    if let Ok(d) = send(http().get(&url), "OIDC discovery", &[]).await
        && let (Some(a), Some(t)) = (
            str_field(&d, &["authorization_endpoint"]),
            str_field(&d, &["token_endpoint"]),
        )
    {
        return (a, t);
    }
    (
        format!("{issuer}/oauth2/authorize"),
        format!("{issuer}/oauth2/token"),
    )
}

/// Runs the xAI login. `show` gets the URL to open; lines on `pasted` are
/// taken as a pasted code or callback URL. Returns adoptable JSON.
pub async fn xai(
    o: &XaiLogin,
    mut pasted: mpsc::Receiver<String>,
    show: impl FnOnce(&str),
) -> anyhow::Result<Value> {
    let (auth_ep, token_ep) = discover(&o.issuer).await;
    let listener = tokio::net::TcpListener::bind(("127.0.0.1", o.port))
        .await
        .with_context(|| {
            format!(
                "listen on 127.0.0.1:{} for the callback (try --port)",
                o.port
            )
        })?;
    let port = listener.local_addr()?.port();
    let redirect = format!("http://127.0.0.1:{port}/callback");
    let verifier = random_b64(32);
    let challenge = URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()));
    let state = random_b64(16);
    let url = url::Url::parse_with_params(
        &auth_ep,
        &[
            ("response_type", "code"),
            ("client_id", &o.client_id),
            ("redirect_uri", &redirect),
            ("scope", &o.scope),
            ("code_challenge", &challenge),
            ("code_challenge_method", "S256"),
            ("state", &state),
            ("nonce", &random_b64(16)),
        ],
    )
    .with_context(|| format!("authorization endpoint {auth_ep:?}"))?;

    let (tx, mut rx) = mpsc::channel::<Result<(String, Option<String>), String>>(1);
    let app = Router::new().route(
        "/callback",
        get(move |Query(q): Query<HashMap<String, String>>| {
            let tx = tx.clone();
            async move {
                let r = from_query(&q);
                let page = match &r {
                    Ok(_) => "<p>Login complete. You can close this window.</p>".to_string(),
                    Err(e) => format!("<p>Login failed: {}</p>", html_escape(e)),
                };
                let _ = tx.send(r).await;
                Html(page)
            }
        }),
    );
    let stop = tokio_util::sync::CancellationToken::new();
    let server = tokio::spawn({
        let stop = stop.clone();
        async move {
            let _ = axum::serve(listener, app)
                .with_graceful_shutdown(stop.cancelled_owned())
                .await;
        }
    });
    show(url.as_str());

    let got = tokio::time::timeout(LOGIN_TIMEOUT, async {
        loop {
            tokio::select! {
                r = rx.recv() => return r.unwrap_or_else(|| Err("callback server stopped".into())),
                line = pasted.recv() => match line {
                    Some(l) if l.trim().is_empty() => continue,
                    Some(l) => return parse_pasted(&l),
                    // No more input (stdin closed): keep waiting for the browser.
                    None => return rx.recv().await.unwrap_or_else(|| Err("callback server stopped".into())),
                },
            }
        }
    })
    .await;
    stop.cancel();
    let _ = server.await;
    let (code, got_state) = got
        .map_err(|_| anyhow!("timed out waiting for the login"))?
        .map_err(|e| anyhow!("login failed: {e}"))?;
    if got_state.as_deref().is_some_and(|s| s != state) {
        bail!("login failed: the state in the callback does not match");
    }

    let r = send(
        http().post(&token_ep).form(&[
            ("grant_type", "authorization_code"),
            ("code", code.as_str()),
            ("redirect_uri", redirect.as_str()),
            ("client_id", o.client_id.as_str()),
            ("code_verifier", verifier.as_str()),
        ]),
        "xAI token endpoint",
        &[&code, &verifier],
    )
    .await?;
    let access = str_field(&r, &["access_token"])
        .ok_or_else(|| anyhow!("xAI token endpoint returned no access_token"))?;
    let refresh = str_field(&r, &["refresh_token"]).ok_or_else(|| {
        anyhow!("xAI token endpoint returned no refresh_token (is offline_access in the scope?)")
    })?;
    let mut out = json!({
        "type": "oauth-xai",
        "access_token": access,
        "refresh_token": refresh,
        "token_type": str_field(&r, &["token_type"]).unwrap_or_else(|| "Bearer".into()),
        "token_endpoint": token_ep,
        "client_id": o.client_id,
        "obtained_at": Utc::now().to_rfc3339(),
    });
    if let Some(i) = str_field(&r, &["id_token"]) {
        out["id_token"] = json!(i);
    }
    if let Some(e) = oauth::expiry(r.get("expires_in"), &access) {
        out["expires_at"] = json!(e.to_rfc3339());
    }
    Ok(out)
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub struct DeviceLogin {
    pub client_id: String,
    /// github.com or a GitHub Enterprise Server URL.
    pub github_url: String,
    pub scope: Option<String>,
}

/// Runs GitHub's device flow for a GitHub App. `show` gets the
/// verification URL and the user code. Returns adoptable JSON.
pub async fn github_app_user(
    o: &DeviceLogin,
    show: impl FnOnce(&str, &str),
) -> anyhow::Result<Value> {
    let base = o.github_url.trim_end_matches('/');
    let mut form = vec![("client_id", o.client_id.as_str())];
    if let Some(s) = &o.scope {
        form.push(("scope", s));
    }
    let d = send(
        http().post(format!("{base}/login/device/code")).form(&form),
        "GitHub device code endpoint",
        &[],
    )
    .await
    .map_err(|e| match oauth::status_of(&e) {
        Some(_) => anyhow!("{e} (is device flow enabled for the app?)"),
        None => e,
    })?;
    let device_code =
        str_field(&d, &["device_code"]).ok_or_else(|| anyhow!("GitHub returned no device_code"))?;
    let user_code =
        str_field(&d, &["user_code"]).ok_or_else(|| anyhow!("GitHub returned no user_code"))?;
    let uri =
        str_field(&d, &["verification_uri"]).unwrap_or_else(|| format!("{base}/login/device"));
    let mut interval = oauth::seconds(d.get("interval")).unwrap_or(5).max(0) as u64;
    let expires_in = oauth::seconds(d.get("expires_in")).unwrap_or(900).max(1) as u64;
    show(&uri, &user_code);

    let token_ep = format!("{base}/login/oauth/access_token");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(expires_in);
    let r = loop {
        tokio::time::sleep(Duration::from_secs(interval).max(Duration::from_millis(20))).await;
        if tokio::time::Instant::now() > deadline {
            bail!("the device code expired before the login was approved");
        }
        let res = send(
            http().post(&token_ep).form(&[
                ("client_id", o.client_id.as_str()),
                ("device_code", device_code.as_str()),
                ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
            ]),
            "GitHub token endpoint",
            &[&device_code],
        )
        .await;
        match res {
            Ok(r) => break r,
            Err(e) => {
                let m = e.to_string();
                if m.contains("authorization_pending") {
                    continue;
                }
                if m.contains("slow_down") {
                    interval += 5;
                    continue;
                }
                return Err(e);
            }
        }
    };
    let access = str_field(&r, &["access_token"])
        .ok_or_else(|| anyhow!("GitHub returned no access_token"))?;
    let now = Utc::now();
    let mut out = json!({
        "type": "github-app-user",
        "client_id": o.client_id,
        "access_token": access,
        "token_type": str_field(&r, &["token_type"]).unwrap_or_else(|| "bearer".into()),
        "token_endpoint": token_ep,
        "obtained_at": now.to_rfc3339(),
    });
    if let Some(rt) = str_field(&r, &["refresh_token"]) {
        out["refresh_token"] = json!(rt);
    }
    if let Some(n) = oauth::seconds(r.get("expires_in")) {
        out["expires_at"] = json!((now + chrono::TimeDelta::seconds(n)).to_rfc3339());
    }
    if let Some(n) = oauth::seconds(r.get("refresh_token_expires_in")) {
        out["refresh_token_expires_at"] = json!((now + chrono::TimeDelta::seconds(n)).to_rfc3339());
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::oauth::testutil::mock;
    use std::sync::{
        Arc,
        atomic::{AtomicU32, Ordering},
    };

    #[test]
    fn pasted_input() {
        assert_eq!(
            parse_pasted("http://127.0.0.1:56121/callback?code=abc&state=xyz").unwrap(),
            ("abc".into(), Some("xyz".into()))
        );
        assert_eq!(parse_pasted(" abc \n").unwrap(), ("abc".into(), None));
        assert_eq!(
            parse_pasted("abc#st").unwrap(),
            ("abc".into(), Some("st".into()))
        );
        assert!(parse_pasted("https://x/cb?error=access_denied").is_err());
        assert!(parse_pasted("").is_err());
    }

    async fn xai_mock() -> crate::oauth::testutil::Mock {
        mock(|r| match r.path.as_str() {
            "/.well-known/openid-configuration" => (404, json!({})),
            "/oauth2/token" => {
                let p = r.params();
                assert_eq!(p["grant_type"], "authorization_code");
                assert_eq!(p["code"], "the-code");
                assert_eq!(p["client_id"], "cid");
                let v = p["code_verifier"].as_str().unwrap();
                assert!(v.len() >= 43);
                assert!(p["redirect_uri"].as_str().unwrap().ends_with("/callback"));
                (200, json!({"access_token": "xa", "refresh_token": "xr", "id_token": "xi", "expires_in": 3600, "token_type": "Bearer"}))
            }
            p => panic!("unexpected {p}"),
        })
        .await
    }

    #[tokio::test]
    async fn xai_browser_callback() {
        let m = xai_mock().await;
        let o = XaiLogin {
            port: 0,
            client_id: "cid".into(),
            issuer: m.url.clone(),
            scope: "openid offline_access".into(),
        };
        let (_keep, rx) = mpsc::channel(1);
        let shown = Arc::new(std::sync::Mutex::new(String::new()));
        let s2 = shown.clone();
        let login =
            tokio::spawn(
                async move { xai(&o, rx, move |u| *s2.lock().unwrap() = u.to_string()).await },
            );
        // Play the browser: follow the redirect_uri with the state.
        let url = loop {
            let u = shown.lock().unwrap().clone();
            if !u.is_empty() {
                break url::Url::parse(&u).unwrap();
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        };
        assert!(url.path().ends_with("/oauth2/authorize"));
        let q: HashMap<String, String> = url.query_pairs().into_owned().collect();
        assert_eq!(q["code_challenge_method"], "S256");
        assert_eq!(q["scope"], "openid offline_access");
        let cb = format!("{}?code=the-code&state={}", q["redirect_uri"], q["state"]);
        let (_, page) = http().get(cb).execute().await.unwrap();
        let page = String::from_utf8_lossy(&page);
        assert!(page.contains("Login complete"));
        let out = login.await.unwrap().unwrap();
        assert_eq!(out["type"], "oauth-xai");
        assert_eq!(out["refresh_token"], "xr");
        assert_eq!(out["token_endpoint"], format!("{}/oauth2/token", m.url));
        assert!(out["expires_at"].is_string());
        // The output is adoptable.
        crate::secret::build(
            "oauth-xai",
            &out.to_string(),
            None,
            crate::secret::Persist::detached("x"),
        )
        .map_err(|e| e.to_string())
        .unwrap();
    }

    #[tokio::test]
    async fn xai_pasted_code_and_state_mismatch() {
        let m = xai_mock().await;
        let o = XaiLogin {
            port: 0,
            client_id: "cid".into(),
            issuer: m.url.clone(),
            scope: "s".into(),
        };
        let (tx, rx) = mpsc::channel(4);
        tx.send("\n".into()).await.unwrap();
        tx.send("the-code".into()).await.unwrap();
        let out = xai(&o, rx, |_| {}).await.unwrap();
        assert_eq!(out["access_token"], "xa");

        let (tx, rx) = mpsc::channel(1);
        tx.send("http://127.0.0.1/callback?code=the-code&state=forged".into())
            .await
            .unwrap();
        let e = xai(&o, rx, |_| {}).await.unwrap_err().to_string();
        assert!(e.contains("state"), "{e}");
    }

    #[tokio::test]
    async fn github_device_flow() {
        let polls = Arc::new(AtomicU32::new(0));
        let p2 = polls.clone();
        let m = mock(move |r| match r.path.as_str() {
            "/login/device/code" => {
                assert_eq!(r.params()["client_id"], "Iv1.abc");
                (200, json!({"device_code": "dc", "user_code": "ABCD-1234", "verification_uri": "https://github.com/login/device", "expires_in": 900, "interval": 0}))
            }
            "/login/oauth/access_token" => {
                let p = r.params();
                assert_eq!(p["grant_type"], "urn:ietf:params:oauth:grant-type:device_code");
                assert_eq!(p["device_code"], "dc");
                if p2.fetch_add(1, Ordering::SeqCst) < 2 {
                    return (200, json!({"error": "authorization_pending"}));
                }
                (200, json!({"access_token": "ghu_t", "expires_in": 28800, "refresh_token": "ghr_t", "refresh_token_expires_in": 15897600, "token_type": "bearer", "scope": ""}))
            }
            p => panic!("unexpected {p}"),
        })
        .await;
        let o = DeviceLogin {
            client_id: "Iv1.abc".into(),
            github_url: format!("{}/", m.url),
            scope: None,
        };
        let mut code = String::new();
        let out = github_app_user(&o, |_, c| code = c.to_string())
            .await
            .unwrap();
        assert_eq!(code, "ABCD-1234");
        assert_eq!(polls.load(Ordering::SeqCst), 3);
        assert_eq!(out["type"], "github-app-user");
        assert_eq!(out["access_token"], "ghu_t");
        assert_eq!(out["refresh_token"], "ghr_t");
        assert_eq!(out["client_id"], "Iv1.abc");
        assert_eq!(
            out["token_endpoint"],
            format!("{}/login/oauth/access_token", m.url)
        );
        assert!(out["expires_at"].is_string() && out["refresh_token_expires_at"].is_string());
        crate::secret::build(
            "github-app-user",
            &out.to_string(),
            None,
            crate::secret::Persist::detached("x"),
        )
        .map_err(|e| e.to_string())
        .unwrap();
    }

    #[tokio::test]
    async fn github_device_flow_denied() {
        let m = mock(|r| match r.path.as_str() {
            "/login/device/code" => (200, json!({"device_code": "dc", "user_code": "U", "interval": 0})),
            _ => (200, json!({"error": "access_denied", "error_description": "The authorization request was denied."})),
        })
        .await;
        let o = DeviceLogin {
            client_id: "Iv1.abc".into(),
            github_url: m.url.clone(),
            scope: None,
        };
        let e = github_app_user(&o, |_, _| {})
            .await
            .unwrap_err()
            .to_string();
        assert!(e.contains("access_denied"), "{e}");
    }
}
