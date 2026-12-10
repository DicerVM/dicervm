//! Agent launchers (`dicer codex`, `dicer claude`, ...) against a daemon
//! with the `local` runtime and, where the agent uses it, the egress proxy.
//! The local runtime's "guest" is this host with its own HOME; nothing is
//! installed (`--no-install`) and the agent command is replaced.

use base64::Engine;
use serde_json::{Value, json};
use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_dicer");
/// Every real token in the fake credentials contains this.
const REAL: &str = "REALSECRET";

struct Env {
    dir: tempfile::TempDir,
    daemon: Child,
}

impl Drop for Env {
    fn drop(&mut self) {
        let _ = self.daemon.kill();
        let _ = self.daemon.wait();
    }
}

/// A host group's config. With a proxy on `bind` (a loopback address, so
/// no dummy interface is needed), free ports and no deny list, since the
/// tests never reach out.
fn group_yaml(name: &str, proxy_bind: Option<&str>) -> String {
    let mut s = format!("    - name: {name}\n      count: 0\n      vcpu: 2\n      ram_gb: 2\n");
    if let Some(b) = proxy_bind {
        s.push_str(&format!(
            "      proxy: {{bind: {b}, http_port: 0, https_port: 0, deny_cidrs: []}}\n"
        ));
    }
    s
}

impl Env {
    fn start(with_proxy: bool) -> Self {
        Self::start_groups(&group_yaml("sbox", with_proxy.then_some("127.0.0.1")))
    }

    fn start_groups(groups: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path();
        for d in ["guest", "host", "state"] {
            std::fs::create_dir_all(p.join(d)).unwrap();
        }
        let sock = p.join("api.sock");
        let cfg = p.join("dicer.yaml");
        std::fs::write(
            &cfg,
            format!(
                "config:\n  host_groups:\n{groups}  api:\n    socket: {}\n",
                sock.display()
            ),
        )
        .unwrap();
        let log = std::fs::File::create(p.join("daemon.log")).unwrap();
        // The local runtime's guest agent runs in the daemon: its home is
        // the daemon's HOME.
        let daemon = Command::new(BIN)
            .arg("up")
            .arg("--runtime=local")
            .arg("--state-dir")
            .arg(p.join("state"))
            .arg("--run-dir")
            .arg(p.join("run"))
            .arg("--log-dir")
            .arg(p.join("log"))
            .arg(&cfg)
            .env("HOME", p.join("guest"))
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let e = Env { dir, daemon };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !e.cmd(&["info"]).status.success() {
            assert!(
                Instant::now() < deadline,
                "daemon did not start: {}",
                std::fs::read_to_string(e.path().join("daemon.log")).unwrap_or_default()
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        e
    }

    /// A raw GET on the API socket: status and JSON body.
    fn api_get(&self, path: &str) -> (u16, Value) {
        use std::io::{Read, Write};
        let mut s = std::os::unix::net::UnixStream::connect(self.path().join("api.sock")).unwrap();
        write!(s, "GET {path} HTTP/1.0\r\nHost: localhost\r\n\r\n").unwrap();
        let mut out = String::new();
        s.read_to_string(&mut out).unwrap();
        let status = out.split_whitespace().nth(1).unwrap().parse().unwrap();
        let body = out.split_once("\r\n\r\n").map(|x| x.1).unwrap_or("");
        (status, serde_json::from_str(body).unwrap_or(Value::Null))
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }
    fn guest(&self) -> PathBuf {
        self.path().join("guest")
    }
    fn host(&self) -> PathBuf {
        self.path().join("host")
    }

    /// A client command with HOME set to the fake host home.
    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .env("DICER_URL", self.path().join("api.sock"))
            .env("HOME", self.host())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env_remove("XDG_CONFIG_HOME")
            .env_remove("DICER_TOKEN")
            .env_remove("DICER_TOKEN_FILE")
            .env_remove("SLICER_URL")
            .env_remove("SLICER_TOKEN")
            .env_remove("SLICER_TOKEN_FILE")
            .env_remove("DICER_AGENT_CMD")
            .env_remove("TMUX")
            .stdin(Stdio::null());
        c
    }

    fn cmd(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    fn ok(&self, args: &[&str]) -> (String, String) {
        let out = self.cmd(args);
        assert!(
            out.status.success(),
            "dicer {args:?} failed: {}\nstdout: {}\nstderr: {}",
            out.status,
            String::from_utf8_lossy(&out.stdout),
            String::from_utf8_lossy(&out.stderr)
        );
        (
            String::from_utf8(out.stdout).unwrap(),
            String::from_utf8(out.stderr).unwrap(),
        )
    }

    fn json(&self, args: &[&str]) -> Value {
        serde_json::from_str(&self.ok(args).0).unwrap()
    }

    fn write_host(&self, rel: &str, data: &str, mode: u32) -> PathBuf {
        let p = self.host().join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(&p, data).unwrap();
        std::fs::set_permissions(&p, std::fs::Permissions::from_mode(mode)).unwrap();
        p
    }

    fn git_identity(&self) {
        self.write_host(
            ".gitconfig",
            "[user]\n\tname = Test User\n\temail = test@example.com\n[credential]\n\thelper = store\n[url \"git@github.com:\"]\n\tinsteadOf = https://github.com/\n",
            0o644,
        );
    }
}

fn mode(p: &Path) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o777
}

/// Fail if any file under `dir` contains a real token.
fn assert_no_real_tokens(dir: &Path) {
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).unwrap() {
            let e = e.unwrap();
            let md = std::fs::symlink_metadata(e.path()).unwrap();
            if md.is_dir() {
                stack.push(e.path());
            } else if md.is_file() {
                let data = std::fs::read(e.path()).unwrap();
                assert!(
                    !String::from_utf8_lossy(&data).contains(REAL),
                    "a real token reached the guest in {}",
                    e.path().display()
                );
            }
        }
    }
}

fn b64(s: &str) -> String {
    base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(s)
}

fn jwt(claims: Value) -> String {
    format!(
        "{}.{}.{}",
        b64(r#"{"alg":"RS256","typ":"JWT"}"#),
        b64(&claims.to_string()),
        b64(&format!("{REAL}-signature"))
    )
}

/// A Codex ChatGPT login whose access token is valid for a day, so the
/// proxy does not refresh it (the token endpoint is not a real one).
fn codex_login() -> String {
    let claims = json!({
        "https://api.openai.com/auth": {"chatgpt_account_id": "acct-123", "chatgpt_plan_type": "plus"},
        "email": "test@example.com",
        "exp": chrono::Utc::now().timestamp() + 86400,
    });
    json!({
        "auth_mode": "chatgpt",
        "OPENAI_API_KEY": null,
        "tokens": {
            "id_token": jwt(claims.clone()),
            "access_token": jwt(claims),
            "refresh_token": format!("rt-{REAL}-codex"),
            "account_id": "acct-123",
        },
        "last_refresh": "2026-01-01T00:00:00Z",
        "token_endpoint": "http://127.0.0.1:9/oauth/token",
    })
    .to_string()
}

fn claude_login() -> String {
    json!({
        "claudeAiOauth": {
            "accessToken": format!("sk-ant-oat01-{REAL}-access"),
            "refreshToken": format!("sk-ant-ort01-{REAL}-refresh"),
            "expiresAt": (chrono::Utc::now().timestamp() + 86400) * 1000,
            "scopes": ["user:inference", "user:profile"],
            "subscriptionType": "max",
        },
        "token_endpoint": "http://127.0.0.1:9/v1/oauth/token",
    })
    .to_string()
}

fn node<'a>(list: &'a Value, name: &str) -> &'a Value {
    list.as_array()
        .unwrap()
        .iter()
        .find(|n| {
            n["tags"]
                .as_array()
                .unwrap()
                .iter()
                .any(|t| t == &format!("name={name}"))
        })
        .unwrap_or_else(|| panic!("no VM named {name} in {list}"))
}

#[test]
fn codex_provision_through_the_proxy_then_reattach() {
    let e = Env::start(true);
    e.git_identity();
    // The dedicated login, as `codex login` would have left it; the
    // agent's own login on the host must not be used.
    e.write_host(
        ".config/dicer/logins/codex/auth.json",
        &codex_login(),
        0o600,
    );
    e.write_host(".codex/auth.json", "host-login-not-used", 0o600);

    let (out, err) = e.ok(&["codex", "--name", "cx", "--tag", "team=a", "--no-install"]);
    assert!(out.contains("Provisioned VM: sbox-"), "{out}");
    assert!(out.contains("dicer codex cx"), "{out}");
    assert!(err.contains("Stored proxy secret dicer-codex"), "{err}");

    let list = e.json(&["ls", "--json"]);
    let n = node(&list, "cx");
    let host = n["hostname"].as_str().unwrap().to_string();
    let tags: Vec<&str> = n["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    for t in ["agent", "codex", "team=a"] {
        assert!(tags.contains(&t), "{tags:?}");
    }

    // Placeholder credentials with the account details, no real token.
    let auth = e.guest().join(".codex/auth.json");
    assert_eq!(mode(&auth), 0o600);
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(v["tokens"]["account_id"], "acct-123");
    assert_eq!(v["tokens"]["refresh_token"], "dicer-placeholder");
    assert_no_real_tokens(&e.guest());

    // Git identity without credentials or rewrites.
    let git = std::fs::read_to_string(e.guest().join(".gitconfig")).unwrap();
    assert!(git.contains("Test User") && git.contains("test@example.com"));
    assert!(
        !git.contains("helper") && !git.contains("insteadof"),
        "{git}"
    );

    // The session script.
    let script = std::fs::read_to_string(e.guest().join(".dicer/codex.sh")).unwrap();
    assert!(script.contains("NODE_EXTRA_CA_CERTS"), "{script}");
    assert!(script.contains("exec codex"), "{script}");

    // Proxy objects: the secret and a client per VM with its rules.
    let secrets = e.json(&["proxy", "secret", "list", "--json"]);
    let s = &secrets.as_array().unwrap()[0];
    assert_eq!(s["name"], "dicer-codex");
    assert_eq!(s["type"], "oauth-codex");
    assert_eq!(s["host"], "chatgpt.com");
    let rules = e.json(&["proxy", "rules", &host, "--json"]);
    let rules = rules.as_array().unwrap();
    assert_eq!(rules[0]["host"], "chatgpt.com");
    assert_eq!(rules[0]["secret"], "dicer-codex");
    assert!(
        rules
            .iter()
            .any(|r| r["host"] == "cloudflare-dns.com" && r["paths"] == json!(["/dns-query"]))
    );
    assert!(
        !rules.iter().any(|r| r["host"] == "github.com"),
        "install hosts without installing: {rules:?}"
    );

    // Reattach by name runs the session script in the workspace; an
    // unchanged login is not handed to the proxy again.
    let (out, err) = e.ok(&[
        "codex",
        "cx",
        "--no-install",
        "--agent-cmd",
        "echo attached-$PWD",
    ]);
    assert!(
        out.contains(&format!("attached-{}", e.guest().display())),
        "{out}"
    );
    assert!(!err.contains("Stored proxy secret"), "{err}");

    // A VM made by another launcher is not reattached.
    let wrong = e.cmd(&["claude", "cx", "--no-install"]);
    assert!(!wrong.status.success());
    assert!(String::from_utf8_lossy(&wrong.stderr).contains("not set up with `dicer claude`"));

    // A new login file is adopted again.
    e.write_host(
        ".config/dicer/logins/codex/auth.json",
        &codex_login().replace("acct-123", "acct-456"),
        0o600,
    );
    let (_, err) = e.ok(&["codex", "cx", "--no-install", "--agent-cmd", "true"]);
    assert!(err.contains("Stored proxy secret dicer-codex"), "{err}");
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&auth).unwrap()).unwrap();
    assert_eq!(v["tokens"]["account_id"], "acct-456");
    assert_no_real_tokens(&e.guest());
}

#[test]
fn claude_workspace_copy_with_rm() {
    let e = Env::start(true);
    let creds = e.write_host("claude-creds.json", &claude_login(), 0o600);
    let proj = e.host().join("src/proj");
    std::fs::create_dir_all(proj.join("node_modules/pkg")).unwrap();
    std::fs::write(proj.join("main.rs"), "fn main() {}\n").unwrap();
    std::fs::write(proj.join("node_modules/pkg/index.js"), "x\n").unwrap();
    std::fs::write(proj.join(".dicerignore"), "# deps\nnode_modules/\n").unwrap();

    let (out, err) = e.ok(&[
        "claude",
        proj.to_str().unwrap(),
        "--rm",
        "--no-install",
        "--credentials",
        creds.to_str().unwrap(),
        "--agent-cmd",
        "echo pwd=$PWD; ls -a; echo env=$NODE_EXTRA_CA_CERTS",
    ]);
    let dest = e.guest().join("src/proj");
    assert!(
        out.contains(&format!("pwd={}", dest.display())),
        "{out}\n{err}"
    );
    assert!(
        out.contains("main.rs") && !out.contains("node_modules"),
        "{out}"
    );
    assert!(out.contains("env=/runner/ca.crt"), "{out}");
    assert!(err.contains("Deleted VM"), "{err}");

    // Same relative path as on the host; ignored files left out.
    assert!(dest.join("main.rs").is_file());
    assert!(!dest.join("node_modules").exists());

    let creds_file = e.guest().join(".claude/.credentials.json");
    assert_eq!(mode(&creds_file), 0o600);
    let v: Value = serde_json::from_str(&std::fs::read_to_string(&creds_file).unwrap()).unwrap();
    assert_eq!(v["claudeAiOauth"]["subscriptionType"], "max");
    let state: Value =
        serde_json::from_str(&std::fs::read_to_string(e.guest().join(".claude.json")).unwrap())
            .unwrap();
    assert_eq!(state["hasCompletedOnboarding"], true);
    assert_no_real_tokens(&e.guest());

    // --rm removed the VM and its proxy client; the secret stays.
    assert_eq!(e.json(&["ls", "--json"]), json!([]));
    assert_eq!(e.json(&["proxy", "client", "list", "--json"]), json!([]));
    let secrets = e.json(&["proxy", "secret", "list", "--json"]);
    assert_eq!(secrets[0]["name"], "dicer-claude");
    assert_eq!(secrets[0]["type"], "oauth-claude");

    // Later launches without login options use the file adopted last, and
    // do not hand it over again while it is unchanged.
    let (out, err) = e.ok(&["claude", "--no-install"]);
    assert!(out.contains("Provisioned VM"), "{out}");
    assert!(!err.contains("Stored proxy secret"), "{err}");
}

#[test]
fn managed_proxies_for_two_host_groups() {
    let e = Env::start_groups(&format!(
        "{}{}{}",
        group_yaml("ga", Some("127.0.0.1")),
        group_yaml("gb", Some("127.0.0.2")),
        group_yaml("plain", None)
    ));
    // Both groups got a CA for their proxy.
    for g in ["ga", "gb"] {
        assert!(e.path().join(format!("state/ca/{g}/ca.crt")).is_file());
        assert!(
            e.path()
                .join(format!("state/proxy/proxy-{g}.crt"))
                .is_file()
        );
    }
    let (s, v) = e.api_get("/proxy/v1/info");
    assert_eq!(s, 400, "{v}");
    assert!(v["error"].as_str().unwrap().contains("ga, gb"), "{v}");
    let (s, v) = e.api_get("/proxy/v1/info?hostgroup=gb");
    assert_eq!(s, 200, "{v}");
    assert_eq!(v["bind"], "127.0.0.2");
    assert_eq!(v["hostgroup"], "gb");
    assert_eq!(v["mode"], "strict");
    assert!(v["https_port"].as_u64().unwrap() > 0);
    assert_eq!(e.api_get("/proxy/v1/info?hostgroup=plain").0, 404);
    assert_eq!(e.api_get("/proxy/v1/nothing").0, 404);

    // One store behind both.
    let token = e.ok(&["proxy", "client", "create", "web-1"]).0;
    assert!(!token.trim().is_empty());
    e.ok(&["proxy", "allow", "web-1", "--host", "example.com"]);
    let rules = e.json(&["proxy", "rules", "web-1", "--json"]);
    assert_eq!(rules[0]["host"], "example.com");

    // The launcher asks for its VM's group.
    e.write_host(
        ".config/dicer/logins/codex/auth.json",
        &codex_login(),
        0o600,
    );
    let (out, err) = e.ok(&["codex", "--hostgroup", "gb", "--no-install", "-n", "c2"]);
    assert!(out.contains("Provisioned VM: gb-"), "{out}\n{err}");
    let out = e.cmd(&["codex", "--hostgroup", "plain", "--no-install"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("host group plain has no egress proxy; add `proxy:` to it"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let clients = e.json(&["proxy", "client", "list", "--json"]);
    assert_eq!(clients.as_array().unwrap().len(), 2, "{clients}");
}

#[test]
fn copy_credentials_without_proxy() {
    let e = Env::start(false);
    e.write_host(
        ".local/share/amp/secrets.json",
        "{\"apiKey\":\"amp\"}",
        0o600,
    );
    e.write_host(".config/amp/settings.json", "{}", 0o644);

    // Agents with a proxy secret type need the proxy unless the files are
    // copied; nothing is created when it is missing.
    let out = e.cmd(&["codex", "--no-install"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr)
            .contains("host group sbox has no egress proxy; add `proxy:` to it"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(e.json(&["ls", "--json"]), json!([]));

    let (out, err) = e.ok(&["amp", "--copy-credentials", "--no-install", "-n", "a1"]);
    assert!(out.contains("Provisioned VM"), "{out}");
    assert!(err.contains("~/.local/share/amp/secrets.json"), "{err}");
    let secrets = e.guest().join(".local/share/amp/secrets.json");
    assert_eq!(
        std::fs::read_to_string(&secrets).unwrap(),
        "{\"apiKey\":\"amp\"}"
    );
    assert_eq!(mode(&secrets), 0o600);
    assert_eq!(mode(&e.guest().join(".config/amp/settings.json")), 0o644);
    assert_eq!(mode(&e.guest().join(".local/share/amp")), 0o700);

    // Pi's whole directory, and the default of copying nothing.
    e.write_host(".pi/agent/auth.json", "{}", 0o600);
    e.ok(&["pi", "--copy-credentials", "--no-install"]);
    assert!(e.guest().join(".pi/agent/auth.json").is_file());
    assert_eq!(mode(&e.guest().join(".pi/agent")), 0o700);
    std::fs::remove_dir_all(e.guest().join(".pi")).unwrap();
    let (_, err) = e.ok(&["pi", "--no-install"]);
    assert!(
        err.contains("No credentials (see --copy-credentials)"),
        "{err}"
    );
    assert!(!e.guest().join(".pi").exists());

    // `dicer workspace`: a clean shell; its subcommand names are reserved.
    let ws = e.host().join("w");
    std::fs::create_dir_all(&ws).unwrap();
    std::fs::write(ws.join("f.txt"), "x").unwrap();
    let (out, _) = e.ok(&[
        "workspace",
        ws.to_str().unwrap(),
        "--rm",
        "--no-install",
        "--agent-cmd",
        "cat f.txt; echo; echo done",
    ]);
    assert!(out.contains("done"), "{out}");
    let up = e.cmd(&["workspace", "up"]);
    assert!(String::from_utf8_lossy(&up.stderr).contains("not implemented"));
    assert_eq!(e.json(&["ls", "--json"]).as_array().unwrap().len(), 3);
}

#[test]
fn workspace_with_a_worktree() {
    let e = Env::start(false);
    e.git_identity();
    let repo = e.host().join("src/repo");
    std::fs::create_dir_all(&repo).unwrap();
    let git = |args: &[&str]| {
        let st = Command::new("git")
            .args(args)
            .current_dir(&repo)
            .env("HOME", e.host())
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .stdout(Stdio::null())
            .status()
            .unwrap();
        assert!(st.success(), "git {args:?}");
    };
    git(&["init", "-q", "-b", "main"]);
    std::fs::write(repo.join("README"), "hi\n").unwrap();
    git(&["add", "README"]);
    git(&["commit", "-q", "-m", "first commit"]);

    // Not a repository: nothing is created.
    let plain = e.host().join("plain");
    std::fs::create_dir_all(&plain).unwrap();
    let out = e.cmd(&["workspace", "--wt", plain.to_str().unwrap(), "--no-install"]);
    assert!(!out.status.success());
    assert_eq!(e.json(&["ls", "--json"]), json!([]));

    let (out, err) = e.ok(&[
        "workspace",
        "--worktree",
        repo.to_str().unwrap(),
        "--rm",
        "--no-install",
        "--agent-cmd",
        "echo pwd=$PWD; git log --oneline",
    ]);
    assert!(out.contains("first commit"), "{out}\n{err}");
    assert_eq!(e.json(&["ls", "--json"]), json!([]));
}
