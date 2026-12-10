//! Agent credentials on the host: a dedicated login per agent under
//! `~/.config/dicer/logins/AGENT`, a given file, or the agent's own live
//! file. They are handed to the egress proxy and never copied to a VM.

use super::spec::{Login, ProxySpec, Spec};
use anyhow::{Context, bail};
use sha2::{Digest, Sha256};
use std::{
    os::unix::fs::{DirBuilderExt, OpenOptionsExt},
    path::{Path, PathBuf},
};

/// GitHub's client id for Copilot in editors; opencode logs in with it too.
const COPILOT_CLIENT_ID: &str = "Iv1.b507a08c87ecfe98";

pub struct Credential {
    /// The file the value came from.
    pub path: PathBuf,
    pub value: String,
    /// Claude Code's `.claude.json` next to a dedicated login (account
    /// details for the placeholder).
    pub claude_state: Option<String>,
    /// Where the adopted hash is kept.
    hash_file: PathBuf,
}

impl Credential {
    pub fn hash(&self) -> String {
        hex(&Sha256::digest(self.value.as_bytes()))
    }

    /// Whether this exact value was handed to the proxy before.
    pub fn adopted_before(&self) -> bool {
        read_adopted(&self.hash_file).is_some_and(|(h, _)| h == self.hash())
    }

    /// Record the hash and the file it came from, which later launches
    /// use when no login is given.
    pub fn mark_adopted(&self) -> anyhow::Result<()> {
        write_private(
            &self.hash_file,
            format!("{} {}\n", self.hash(), self.path.display()).as_bytes(),
        )
    }
}

/// `HASH PATH` from the adopted record.
fn read_adopted(f: &Path) -> Option<(String, PathBuf)> {
    let text = std::fs::read_to_string(f).ok()?;
    let line = text.lines().next()?;
    let (h, p) = line.split_once(' ').unwrap_or((line, ""));
    Some((h.to_string(), PathBuf::from(p)))
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

pub fn home() -> anyhow::Result<PathBuf> {
    std::env::var_os("HOME")
        .filter(|h| !h.is_empty())
        .map(PathBuf::from)
        .context("HOME is not set")
}

/// `~/.config/dicer/logins/AGENT` (honours XDG_CONFIG_HOME).
pub fn login_dir(agent: &str) -> anyhow::Result<PathBuf> {
    let config = match std::env::var_os("XDG_CONFIG_HOME").filter(|v| !v.is_empty()) {
        Some(c) => PathBuf::from(c),
        None => home()?.join(".config"),
    };
    Ok(config.join("dicer").join("logins").join(agent))
}

fn private_dir(dir: &Path) -> anyhow::Result<()> {
    std::fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(dir)
        .with_context(|| format!("create {}", dir.display()))?;
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    Ok(())
}

fn write_private(path: &Path, data: &[u8]) -> anyhow::Result<()> {
    use std::io::Write;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .with_context(|| format!("write {}", path.display()))?;
    f.write_all(data)?;
    Ok(())
}

pub struct Options<'a> {
    /// Log in again even when a login exists.
    pub login: bool,
    /// Adopt this file.
    pub credentials: Option<&'a Path>,
    /// Adopt the agent's live file on the host.
    pub adopt_host: bool,
    /// Run a login when there is none (otherwise return None).
    pub interactive: bool,
}

/// Find or create the credential for `spec`.
/// Without options, the dedicated login is used, or else the file adopted
/// last time (from `--credentials`), or else a new login is made.
pub async fn obtain(
    spec: &Spec,
    p: &ProxySpec,
    o: &Options<'_>,
) -> anyhow::Result<Option<Credential>> {
    let dir = login_dir(spec.name)?;
    let hash_file = dir.join("adopted");
    let dedicated = dir.join(p.login_file);
    let previous = read_adopted(&hash_file)
        .map(|(_, p)| p)
        .filter(|f| f.is_file() && *f != dedicated);
    let (path, state) = if let Some(f) = o.credentials {
        (f.to_path_buf(), None)
    } else if o.adopt_host {
        let f = home()?.join(p.host_file);
        eprintln!(
            "Warning: adopting {} from the host. The proxy refreshes this login and rotates its refresh token, after which {} on this host has to log in again. A dedicated login (the default) avoids that.",
            f.display(),
            spec.title
        );
        (f, None)
    } else if let Some(prev) = previous.filter(|_| !o.login && !dedicated.exists()) {
        (prev, None)
    } else {
        let f = dedicated;
        if o.login || !f.exists() {
            if !o.interactive {
                return Ok(None);
            }
            private_dir(&dir)?;
            login(spec, p, &dir).await?;
            if !f.exists() {
                bail!(
                    "the login did not write {}; log in again with --login, or pass a credentials file with --credentials",
                    f.display()
                );
            }
        }
        let state = (p.login == Login::Claude)
            .then(|| std::fs::read_to_string(dir.join(".claude.json")).ok())
            .flatten();
        (f, state)
    };
    let value = std::fs::read_to_string(&path)
        .with_context(|| format!("read credentials {}", path.display()))?
        .trim_end()
        .to_string();
    if value.is_empty() {
        bail!("{} is empty", path.display());
    }
    if o.credentials.is_some() || o.adopt_host {
        private_dir(&dir)?;
    }
    Ok(Some(Credential {
        path,
        value,
        claude_state: state,
        hash_file,
    }))
}

fn have(program: &str) -> bool {
    std::env::var_os("PATH").is_some_and(|paths| {
        std::env::split_paths(&paths).any(|d| {
            let p = d.join(program);
            p.is_file() && nix::unistd::access(&p, nix::unistd::AccessFlags::X_OK).is_ok()
        })
    })
}

async fn run_login(program: &str, args: &[&str], env: (&str, &Path)) -> anyhow::Result<()> {
    eprintln!(
        "Running `{program} {}` with {}={} for a login that only DicerVM uses.",
        args.join(" "),
        env.0,
        env.1.display()
    );
    let status = tokio::process::Command::new(program)
        .args(args)
        .env(env.0, env.1)
        .status()
        .await
        .with_context(|| format!("run {program}"))?;
    if !status.success() {
        bail!("`{program} {}` failed ({status})", args.join(" "));
    }
    Ok(())
}

fn missing_tool(spec: &Spec, program: &str, p: &ProxySpec) -> anyhow::Error {
    anyhow::anyhow!(
        "{} needs a login on this host, made with `{program}`, which is not installed. Install it and run this again, or pass a credentials file with --credentials FILE (the {} a {} login writes, ~/{} by default)",
        spec.title,
        p.login_file,
        program,
        p.host_file
    )
}

async fn login(spec: &Spec, p: &ProxySpec, dir: &Path) -> anyhow::Result<()> {
    match p.login {
        Login::Codex => {
            if !have("codex") {
                return Err(missing_tool(spec, "codex", p));
            }
            // Keep the login in auth.json rather than the system keyring.
            let cfg = dir.join("config.toml");
            if !cfg.exists() {
                write_private(&cfg, b"cli_auth_credentials_store = \"file\"\n")?;
            }
            run_login("codex", &["login"], ("CODEX_HOME", dir)).await
        }
        Login::Claude => {
            if !have("claude") {
                return Err(missing_tool(spec, "claude", p));
            }
            run_login("claude", &["auth", "login"], ("CLAUDE_CONFIG_DIR", dir)).await
        }
        Login::GithubCopilot => {
            let o = dicer_proxy::login::DeviceLogin {
                client_id: COPILOT_CLIENT_ID.into(),
                github_url: "https://github.com".into(),
                scope: Some("read:user".into()),
            };
            let v = dicer_proxy::login::github_app_user(&o, |uri, code| {
                eprintln!(
                    "Log in to GitHub for {}: open {uri} and enter the code {code}",
                    spec.title
                );
                eprintln!("Waiting for the login to be approved...");
            })
            .await?;
            write_private(
                &dir.join(p.login_file),
                (serde_json::to_string_pretty(&v)? + "\n").as_bytes(),
            )
        }
    }
}
