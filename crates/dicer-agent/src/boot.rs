//! Boot-time guest setup.
//!
//! At startup the agent fetches its [`BootConfig`] from the daemon (vsock CID 2,
//! port [`BOOT_PORT`], HTTP/1.1) and applies it: hostname, DNS, fork fixups,
//! SSH keys, CA certificates, secrets and userdata. Every step is idempotent and logged, and a
//! failing step never stops the others.

use crate::{
    error::{ApiError, ApiResult},
    state::AppState,
    user::{self, RunAs},
};
use anyhow::{Context, anyhow, bail};
use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use bytes::Bytes;
use dicer_types::boot::{BOOT_PORT, BootConfig, SECRETS_DIR, SecretFile, UserdataResult};
use http_body_util::{BodyExt, Full};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use nix::unistd::{Gid, Uid};
use serde::{Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::{
    collections::HashSet,
    io::Write,
    net::SocketAddr,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::io::{AsyncRead, AsyncWrite};

/// The host's vsock CID.
pub const HOST_CID: u32 = tokio_vsock::VMADDR_CID_HOST;

/// Where the daemon's boot endpoint is.
#[derive(Debug, Clone)]
pub enum BootTarget {
    Vsock {
        cid: u32,
        port: u32,
    },
    /// Plain TCP (development and tests).
    Tcp(SocketAddr),
}

impl Default for BootTarget {
    fn default() -> Self {
        Self::Vsock {
            cid: HOST_CID,
            port: BOOT_PORT,
        }
    }
}

/// Filesystem locations the boot routine writes to. The defaults are the real
/// guest paths; tests point them at a temporary directory.
#[derive(Debug, Clone)]
pub struct BootPaths {
    /// `/etc`: hostname, hosts, resolv.conf, machine-id, ssh/.
    pub etc: PathBuf,
    /// `/run/dicer/secrets`.
    pub secrets_dir: PathBuf,
    /// Userdata output log.
    pub userdata_log: PathBuf,
    /// Call `sethostname(2)` (needs root).
    pub set_kernel_hostname: bool,
    /// User whose `authorized_keys` get the SSH keys and who is exported to
    /// userdata as `TARGET_USER`; `None` means [`user::default_user`].
    pub user: Option<RunAs>,
    /// Trust store locations for `ca_certs`.
    pub ca: crate::ca::CaPaths,
}

impl Default for BootPaths {
    fn default() -> Self {
        Self {
            etc: "/etc".into(),
            secrets_dir: SECRETS_DIR.into(),
            userdata_log: "/var/log/dicer-userdata.log".into(),
            set_kernel_hostname: true,
            user: None,
            ca: crate::ca::CaPaths::default(),
        }
    }
}

impl BootPaths {
    fn user(&self) -> RunAs {
        self.user.clone().unwrap_or_else(user::default_user)
    }
}

/// Boot routine configuration, shared with the `POST /v1/secrets/sync` handler.
#[derive(Debug)]
pub struct Boot {
    pub target: BootTarget,
    pub paths: BootPaths,
    /// How long to keep retrying the initial `GET /v1/boot`.
    pub fetch_timeout: Duration,
    secrets_lock: tokio::sync::Mutex<()>,
}

impl Boot {
    pub fn new(target: BootTarget, paths: BootPaths) -> Self {
        Self {
            target,
            paths,
            fetch_timeout: Duration::from_secs(30),
            secrets_lock: tokio::sync::Mutex::new(()),
        }
    }

    pub fn with_fetch_timeout(mut self, t: Duration) -> Self {
        self.fetch_timeout = t;
        self
    }

    /// One HTTP/1.1 request to the daemon; returns status and body.
    async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<Vec<u8>>,
    ) -> anyhow::Result<(StatusCode, Bytes)> {
        match &self.target {
            BootTarget::Vsock { cid, port } => {
                let io =
                    tokio_vsock::VsockStream::connect(tokio_vsock::VsockAddr::new(*cid, *port))
                        .await
                        .with_context(|| format!("connect vsock {cid}:{port}"))?;
                request_on(io, method, path, body).await
            }
            BootTarget::Tcp(addr) => {
                let io = tokio::net::TcpStream::connect(addr)
                    .await
                    .with_context(|| format!("connect {addr}"))?;
                request_on(io, method, path, body).await
            }
        }
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> anyhow::Result<T> {
        let (status, body) = self.request(Method::GET, path, None).await?;
        if !status.is_success() {
            bail!(
                "GET {path}: {status}: {}",
                String::from_utf8_lossy(&body).trim()
            );
        }
        serde_json::from_slice(&body).with_context(|| format!("GET {path}: decode"))
    }

    async fn post_json<T: Serialize>(&self, path: &str, v: &T) -> anyhow::Result<()> {
        let (status, body) = self
            .request(Method::POST, path, Some(serde_json::to_vec(v)?))
            .await?;
        if !status.is_success() {
            bail!(
                "POST {path}: {status}: {}",
                String::from_utf8_lossy(&body).trim()
            );
        }
        Ok(())
    }

    /// `GET /v1/boot`, retrying with backoff until `fetch_timeout`.
    pub async fn fetch_config(&self) -> anyhow::Result<BootConfig> {
        let deadline = Instant::now() + self.fetch_timeout;
        let mut delay = Duration::from_millis(100);
        loop {
            match self.get_json::<BootConfig>("/v1/boot").await {
                Ok(c) => return Ok(c),
                Err(e) if Instant::now() + delay < deadline => {
                    tracing::debug!("boot config not available yet: {e:#}");
                    tokio::time::sleep(delay).await;
                    delay = (delay * 2).min(Duration::from_secs(2));
                }
                Err(e) => return Err(e),
            }
        }
    }

    /// Fetch the current secrets and write them to the secrets directory,
    /// removing ones no longer granted. Returns the number written.
    pub async fn sync_secrets(&self) -> anyhow::Result<usize> {
        let _guard = self.secrets_lock.lock().await;
        let secrets: Vec<SecretFile> = self.get_json("/v1/secrets").await?;
        apply_secrets(&self.paths.secrets_dir, &secrets)
    }
}

async fn request_on<S>(
    io: S,
    method: Method,
    path: &str,
    body: Option<Vec<u8>>,
) -> anyhow::Result<(StatusCode, Bytes)>
where
    S: AsyncRead + AsyncWrite + Unpin + Send + 'static,
{
    let (mut sender, conn) = hyper::client::conn::http1::handshake(TokioIo::new(io)).await?;
    tokio::spawn(async move {
        if let Err(e) = conn.await {
            tracing::debug!("boot connection: {e}");
        }
    });
    let mut req = Request::builder()
        .method(method)
        .uri(path)
        .header(hyper::header::HOST, "dicerd");
    if body.is_some() {
        req = req.header(hyper::header::CONTENT_TYPE, "application/json");
    }
    let req = req.body(Full::new(Bytes::from(body.unwrap_or_default())))?;
    let resp = sender.send_request(req).await?;
    let status = resp.status();
    let body = resp.into_body().collect().await?.to_bytes();
    Ok((status, body))
}

/// Remove a userdata result left over from a previous boot or from the VM this
/// one was forked from, so health doesn't report it before this boot's
/// userdata has been dealt with. [`run`] restores it if userdata already ran.
pub fn clear_userdata_result(state: &AppState) {
    let _ = std::fs::remove_file(state.userdata_exit_file());
}

/// The boot routine, run in the background by `serve`.
pub async fn run(boot: Arc<Boot>, state: AppState) {
    // Only inside a VM: the disk may be larger than the image's filesystem.
    if matches!(boot.target, BootTarget::Vsock { .. }) {
        let r = tokio::task::spawn_blocking(crate::rootfs::grow_root)
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r);
        step("root filesystem", r);
    }
    let cfg = match boot.fetch_config().await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("boot: no config from host, skipping guest setup: {e:#}");
            state.mark_setup_done();
            return;
        }
    };
    tracing::info!("boot: config received for {:?}", cfg.hostname);
    let p = &boot.paths;

    if !cfg.hostname.is_empty() {
        step("hostname", apply_hostname(p, &cfg.hostname));
    }
    if crate::proxy::manages_resolv_conf() {
        tracing::info!("boot: dns: left to the proxy helper");
    } else if !cfg.dns_servers.is_empty() {
        step("dns", apply_dns(&p.etc, &cfg.dns_servers));
    }
    for fixup in &cfg.fixups {
        let apply: fn(&Path) -> anyhow::Result<()> = match fixup.as_str() {
            "machine-id" => regen_machine_id,
            "ssh-host-keys" => regen_ssh_host_keys,
            "hostname" => continue, // applied above
            other => {
                tracing::warn!("boot: unknown fixup {other:?}");
                continue;
            }
        };
        // Once per VM: a fork gets a new hostname, a reboot keeps it.
        let marker = state.state_dir.join(format!(
            "fixup-{fixup}-{}.done",
            short_hash(&[&cfg.hostname])
        ));
        if marker.exists() {
            tracing::info!("boot: fixup {fixup}: already applied");
            continue;
        }
        let r = apply(&p.etc);
        if r.is_ok() {
            let _ = std::fs::create_dir_all(&state.state_dir);
            let _ = std::fs::write(&marker, b"");
        }
        step(&format!("fixup {fixup}"), r);
    }
    if !cfg.ssh_keys.is_empty() {
        step(
            "ssh keys",
            install_ssh_keys(&p.user(), &cfg.ssh_keys).map(|n| format!("{n} added")),
        );
    }
    if !cfg.ca_certs.is_empty() {
        let ca = p.ca.clone();
        let certs = cfg.ca_certs.clone();
        let r = tokio::task::spawn_blocking(move || ca.install(&certs))
            .await
            .map_err(anyhow::Error::from)
            .and_then(|r| r);
        step("ca certificates", r.map(|n| format!("{n} added")));
    }
    match boot.sync_secrets().await {
        Ok(n) => tracing::info!("boot: secrets: {n} written"),
        Err(e) => tracing::warn!("boot: secrets failed: {e:#}"),
    }
    // Ready for commands; userdata has its own wait mode (`wait=userdata`).
    state.mark_setup_done();
    run_userdata(&boot, &state, &cfg).await;
    tracing::info!("boot: guest setup done");
}

fn step<T: std::fmt::Debug>(name: &str, r: anyhow::Result<T>) {
    match r {
        Ok(v) => tracing::info!("boot: {name}: ok {v:?}"),
        Err(e) => tracing::warn!("boot: {name} failed: {e:#}"),
    }
}

/// Write `data` to `path` via a temp file and rename (which also replaces a
/// symlink rather than following it). `owner` is applied only when root.
pub fn write_atomic(
    path: &Path,
    data: &[u8],
    mode: u32,
    owner: Option<(u32, u32)>,
) -> anyhow::Result<()> {
    let dir = path.parent().ok_or_else(|| anyhow!("no parent dir"))?;
    let name = path
        .file_name()
        .ok_or_else(|| anyhow!("no file name"))?
        .to_string_lossy();
    let tmp = dir.join(format!(".{name}.dicer-tmp"));
    let _ = std::fs::remove_file(&tmp);
    let res = (|| -> anyhow::Result<()> {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(mode)
            .open(&tmp)
            .with_context(|| format!("create {}", tmp.display()))?;
        f.write_all(data)?;
        f.set_permissions(std::fs::Permissions::from_mode(mode))?;
        if let Some((uid, gid)) = owner
            && Uid::current().is_root()
        {
            nix::unistd::fchown(&f, Some(Uid::from_raw(uid)), Some(Gid::from_raw(gid)))?;
        }
        f.sync_all()?;
        std::fs::rename(&tmp, path).with_context(|| format!("rename to {}", path.display()))?;
        Ok(())
    })();
    if res.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    res
}

/// Like [`write_atomic`] with mode 0644, but skipped when `path` is already a
/// regular file with that content.
fn write_if_changed(path: &Path, data: &str) -> anyhow::Result<bool> {
    let is_file = std::fs::symlink_metadata(path)
        .map(|m| m.file_type().is_file())
        .unwrap_or(false);
    if is_file && std::fs::read_to_string(path).ok().as_deref() == Some(data) {
        return Ok(false);
    }
    write_atomic(path, data.as_bytes(), 0o644, None)?;
    Ok(true)
}

pub(crate) fn apply_hostname(p: &BootPaths, hostname: &str) -> anyhow::Result<()> {
    if p.set_kernel_hostname {
        nix::unistd::sethostname(hostname).context("sethostname")?;
    }
    write_if_changed(&p.etc.join("hostname"), &format!("{hostname}\n"))?;
    let hosts = p.etc.join("hosts");
    let current = std::fs::read_to_string(&hosts).unwrap_or_default();
    write_if_changed(&hosts, &hosts_with(&current, hostname))?;
    Ok(())
}

/// `hosts` with a `127.0.1.1 <hostname>` entry (replacing any existing
/// `127.0.1.1` line).
pub fn hosts_with(hosts: &str, hostname: &str) -> String {
    let entry = format!("127.0.1.1\t{hostname}");
    let mut out = String::new();
    let mut found = false;
    if hosts.trim().is_empty() {
        out.push_str("127.0.0.1\tlocalhost\n::1\tlocalhost ip6-localhost ip6-loopback\n");
    }
    for line in hosts.lines() {
        if line.split_whitespace().next() == Some("127.0.1.1") {
            if !found {
                out.push_str(&entry);
                out.push('\n');
                found = true;
            }
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    if !found {
        out.push_str(&entry);
        out.push('\n');
    }
    out
}

pub(crate) fn apply_dns(etc: &Path, servers: &[String]) -> anyhow::Result<()> {
    let mut conf = String::from("# Written by dicer-agent\n");
    for s in servers {
        conf.push_str(&format!("nameserver {s}\n"));
    }
    write_if_changed(&etc.join("resolv.conf"), &conf)?;
    Ok(())
}

pub(crate) fn regen_machine_id(etc: &Path) -> anyhow::Result<()> {
    let id = format!("{:032x}\n", rand::random::<u128>());
    write_atomic(&etc.join("machine-id"), id.as_bytes(), 0o444, None)
}

pub(crate) fn regen_ssh_host_keys(etc: &Path) -> anyhow::Result<()> {
    let ssh = etc.join("ssh");
    if let Ok(rd) = std::fs::read_dir(&ssh) {
        for e in rd.flatten() {
            if e.file_name().to_string_lossy().starts_with("ssh_host_") {
                std::fs::remove_file(e.path())
                    .with_context(|| format!("remove {}", e.path().display()))?;
            }
        }
    }
    let Some(keygen) = find_program("ssh-keygen") else {
        tracing::info!("boot: ssh-keygen not installed; host keys removed only");
        return Ok(());
    };
    let mut cmd = std::process::Command::new(keygen);
    cmd.arg("-A");
    let system = etc == Path::new("/etc");
    if !system {
        // `-f <prefix>` writes to `<prefix>/etc/ssh`.
        cmd.arg("-f").arg(etc.parent().unwrap_or(Path::new("/")));
    }
    let status = cmd.status().context("ssh-keygen -A")?;
    if !status.success() {
        bail!("ssh-keygen -A: {status}");
    }
    if system && let Some(systemctl) = find_program("systemctl") {
        // sshd may already have loaded the old keys.
        let _ = std::process::Command::new(systemctl)
            .args(["try-restart", "ssh.service", "sshd.service"])
            .status();
    }
    Ok(())
}

pub(crate) fn find_program(name: &str) -> Option<PathBuf> {
    crate::process::DEFAULT_PATH
        .split(':')
        .map(|d| Path::new(d).join(name))
        .find(|p| p.is_file())
}

/// Append keys missing from `<home>/.ssh/authorized_keys`. Returns how many
/// were added.
pub fn install_ssh_keys(who: &RunAs, keys: &[String]) -> anyhow::Result<usize> {
    let root = Uid::current().is_root();
    let chown = |p: &Path| -> anyhow::Result<()> {
        if root {
            nix::unistd::chown(
                p,
                Some(Uid::from_raw(who.uid)),
                Some(Gid::from_raw(who.gid)),
            )
            .with_context(|| format!("chown {}", p.display()))?;
        }
        Ok(())
    };
    let dir = who.home.join(".ssh");
    if !dir.is_dir() {
        std::fs::create_dir_all(&dir).with_context(|| format!("mkdir {}", dir.display()))?;
        chown(&dir)?;
    }
    std::fs::set_permissions(&dir, std::fs::Permissions::from_mode(0o700))?;
    let file = dir.join("authorized_keys");
    let existing = std::fs::read_to_string(&file).unwrap_or_default();
    let have: HashSet<&str> = existing.lines().map(str::trim).collect();
    let mut add = String::new();
    let mut added = 0;
    let mut seen = HashSet::new();
    for k in keys.iter().map(|k| k.trim()) {
        if k.is_empty() || have.contains(k) || !seen.insert(k) {
            continue;
        }
        add.push_str(k);
        add.push('\n');
        added += 1;
    }
    let mut f = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&file)
        .with_context(|| format!("open {}", file.display()))?;
    if added > 0 {
        if !existing.is_empty() && !existing.ends_with('\n') {
            f.write_all(b"\n")?;
        }
        f.write_all(add.as_bytes())?;
    }
    f.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    chown(&file)?;
    Ok(added)
}

/// Reject names that could escape the secrets directory.
pub fn valid_secret_name(name: &str) -> bool {
    !name.is_empty()
        && !name.contains('/')
        && !name.contains('\0')
        && !name.contains("..")
        && name != "."
}

/// Parse an octal permission string (`"0600"`, `"640"`); empty means 0600.
pub fn parse_mode(s: &str) -> Option<u32> {
    let s = s.trim();
    if s.is_empty() {
        return Some(0o600);
    }
    let s = s.strip_prefix("0o").unwrap_or(s);
    u32::from_str_radix(s, 8).ok().filter(|m| *m <= 0o7777)
}

/// Write `secrets` into `dir` and remove files there that aren't listed.
/// Returns the number written.
pub fn apply_secrets(dir: &Path, secrets: &[SecretFile]) -> anyhow::Result<usize> {
    std::fs::create_dir_all(dir).with_context(|| format!("mkdir {}", dir.display()))?;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o755))?;
    if Uid::current().is_root() {
        nix::unistd::chown(dir, Some(Uid::from_raw(0)), Some(Gid::from_raw(0)))?;
    }
    let mut keep = HashSet::new();
    let mut written = 0;
    for s in secrets {
        if !valid_secret_name(&s.name) {
            tracing::warn!("secrets: skipping invalid name {:?}", s.name);
            continue;
        }
        keep.insert(s.name.as_str());
        let mode = parse_mode(&s.permissions).unwrap_or_else(|| {
            tracing::warn!(
                "secrets: {}: bad permissions {:?}, using 0600",
                s.name,
                s.permissions
            );
            0o600
        });
        let data = match B64.decode(s.data.trim()) {
            Ok(d) => d,
            Err(e) => {
                tracing::warn!("secrets: {}: invalid base64: {e}", s.name);
                continue;
            }
        };
        match write_atomic(&dir.join(&s.name), &data, mode, Some((s.uid, s.gid))) {
            Ok(()) => written += 1,
            Err(e) => tracing::warn!("secrets: {}: {e:#}", s.name),
        }
    }
    for e in std::fs::read_dir(dir)?.flatten() {
        let name = e.file_name();
        let name = name.to_string_lossy();
        if keep.contains(name.as_ref()) {
            continue;
        }
        let path = e.path();
        let r = if e.file_type().map(|t| t.is_dir()).unwrap_or(false) {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_file(&path)
        };
        match r {
            Ok(()) => tracing::info!("secrets: removed {name}"),
            Err(err) => tracing::warn!("secrets: remove {}: {err}", path.display()),
        }
    }
    Ok(written)
}

/// Marker recording that this userdata already ran on this VM; holds the exit
/// code. Keyed by hostname too, so a fork with the same userdata runs it again.
pub(crate) fn userdata_marker(state: &AppState, cfg: &BootConfig) -> PathBuf {
    let hash = short_hash(&[&cfg.hostname, &cfg.userdata]);
    state.state_dir.join(format!("userdata-{hash}.done"))
}

pub(crate) fn short_hash(parts: &[&str]) -> String {
    let mut h = Sha256::new();
    for p in parts {
        h.update(p.as_bytes());
        h.update([0]);
    }
    hex::encode(&h.finalize()[..16])
}

fn record_exit(state: &AppState, code: i32) {
    let _ = std::fs::create_dir_all(&state.state_dir);
    if let Err(e) = write_atomic(
        &state.userdata_exit_file(),
        format!("{code}\n").as_bytes(),
        0o644,
        None,
    ) {
        tracing::warn!("boot: record userdata exit code: {e:#}");
    }
}

async fn run_userdata(boot: &Boot, state: &AppState, cfg: &BootConfig) {
    if cfg.userdata.trim().is_empty() {
        record_exit(state, 0);
        return;
    }
    let marker = userdata_marker(state, cfg);
    if let Some(code) = std::fs::read_to_string(&marker)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
    {
        tracing::info!("boot: userdata already ran (exit {code}), not re-running");
        record_exit(state, code);
        return;
    }
    tracing::info!("boot: running userdata");
    let code = match exec_userdata(&boot.paths, state, &cfg.userdata).await {
        Ok(c) => c,
        Err(e) => {
            tracing::warn!("boot: userdata failed to start: {e:#}");
            127
        }
    };
    tracing::info!("boot: userdata exited with {code}");
    if let Err(e) = write_atomic(&marker, format!("{code}\n").as_bytes(), 0o644, None) {
        tracing::warn!("boot: write userdata marker: {e:#}");
    }
    record_exit(state, code);
    let result = UserdataResult { exit_code: code };
    for attempt in 0..5 {
        match boot.post_json("/v1/userdata", &result).await {
            Ok(()) => return,
            Err(e) => {
                tracing::warn!(
                    "boot: report userdata result (attempt {}): {e:#}",
                    attempt + 1
                );
                tokio::time::sleep(Duration::from_millis(500 << attempt)).await;
            }
        }
    }
}

async fn exec_userdata(p: &BootPaths, state: &AppState, script: &str) -> anyhow::Result<i32> {
    std::fs::create_dir_all(&state.state_dir)?;
    let file = state.state_dir.join("userdata.sh");
    write_atomic(&file, script.as_bytes(), 0o700, None)?;
    if let Some(d) = p.userdata_log.parent() {
        let _ = std::fs::create_dir_all(d);
    }
    let log = std::fs::OpenOptions::new()
        .append(true)
        .create(true)
        .mode(0o600)
        .open(&p.userdata_log)
        .with_context(|| format!("open {}", p.userdata_log.display()))?;
    let shell = if Path::new("/bin/bash").exists() {
        "/bin/bash"
    } else {
        "/bin/sh"
    };
    let target = p.user();
    let status = tokio::process::Command::new(shell)
        .arg(&file)
        .env_clear()
        .env("PATH", crate::process::DEFAULT_PATH)
        .env("HOME", "/root")
        .env("USER", "root")
        .env("LANG", "C.UTF-8")
        .env("TARGET_USER", &target.name)
        .current_dir("/")
        .stdin(std::process::Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .status()
        .await
        .with_context(|| format!("spawn {shell}"))?;
    Ok(crate::process::decode_status(status).0)
}

/// `POST /v1/secrets/sync`: re-fetch secrets from the daemon and rewrite them.
pub async fn sync_handler(State(state): State<AppState>) -> ApiResult<Json<serde_json::Value>> {
    let boot = state.boot.clone().ok_or_else(|| {
        ApiError::new(
            axum::http::StatusCode::SERVICE_UNAVAILABLE,
            "boot channel to the host is not configured",
        )
    })?;
    let n = boot.sync_secrets().await?;
    Ok(Json(serde_json::json!({ "synced": n })))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts_entry() {
        assert_eq!(
            hosts_with("127.0.0.1 localhost\n127.0.1.1 old\n", "new"),
            "127.0.0.1 localhost\n127.0.1.1\tnew\n"
        );
        let h = hosts_with("127.0.0.1 localhost", "vm-1");
        assert_eq!(h, "127.0.0.1 localhost\n127.0.1.1\tvm-1\n");
        assert_eq!(hosts_with(&h, "vm-1"), h);
        assert!(hosts_with("", "x").contains("localhost"));
    }

    #[test]
    fn secret_names_and_modes() {
        assert!(valid_secret_name("api-key.txt"));
        for bad in ["", ".", "..", "../x", "a/b", "x..y"] {
            assert!(!valid_secret_name(bad), "{bad}");
        }
        assert_eq!(parse_mode(""), Some(0o600));
        assert_eq!(parse_mode("0640"), Some(0o640));
        assert_eq!(parse_mode("755"), Some(0o755));
        assert_eq!(parse_mode("999"), None);
    }
}
