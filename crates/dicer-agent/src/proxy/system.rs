//! The guest files `proxy install` changes and `proxy uninstall` restores:
//! proxy variables in `/etc/environment`, an apt config file, Docker's
//! `daemon.json`, the resolver configuration and the systemd unit.

use anyhow::Context;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::config::{ProxyConfig, Restore, Saved};
use crate::boot::write_atomic;

pub const UNIT_NAME: &str = "dicer-proxy-helper.service";
const ENV_BEGIN: &str = "# BEGIN dicer-proxy (managed by dicer-agent proxy install)";
const ENV_END: &str = "# END dicer-proxy";
pub const NO_PROXY: &str = "localhost,127.0.0.1,::1";

/// Where the files live; tests point this at a temporary directory.
#[derive(Debug, Clone)]
pub struct SystemPaths {
    pub etc: PathBuf,
    pub unit_dir: PathBuf,
}

impl Default for SystemPaths {
    fn default() -> Self {
        Self {
            etc: "/etc".into(),
            unit_dir: "/etc/systemd/system".into(),
        }
    }
}

impl SystemPaths {
    pub fn environment(&self) -> PathBuf {
        self.etc.join("environment")
    }
    pub fn apt_conf(&self) -> PathBuf {
        self.etc.join("apt/apt.conf.d/90dicer-proxy")
    }
    pub fn docker_daemon(&self) -> PathBuf {
        self.etc.join("docker/daemon.json")
    }
    pub fn resolv_conf(&self) -> PathBuf {
        self.etc.join("resolv.conf")
    }
    pub fn resolved_dropin(&self) -> PathBuf {
        self.etc.join("systemd/resolved.conf.d/dicer-proxy.conf")
    }
    pub fn unit(&self) -> PathBuf {
        self.unit_dir.join(UNIT_NAME)
    }
}

fn read_opt(path: &Path) -> anyhow::Result<Option<String>> {
    match std::fs::read_to_string(path) {
        Ok(s) => Ok(Some(s)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e).with_context(|| format!("read {}", path.display())),
    }
}

fn write(path: &Path, data: &str, mode: u32) -> anyhow::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).with_context(|| format!("create {}", dir.display()))?;
    }
    write_atomic(path, data.as_bytes(), mode, None)
}

fn remove_file(path: &Path) -> anyhow::Result<()> {
    match std::fs::remove_file(path) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e).with_context(|| format!("remove {}", path.display())),
    }
}

// ------------------------------------------------------------ environment

/// `text` without the managed block.
fn strip_env_block(text: &str) -> String {
    let mut out = String::new();
    let mut inside = false;
    for line in text.lines() {
        if line == ENV_BEGIN {
            inside = true;
        } else if inside && line == ENV_END {
            inside = false;
        } else if !inside {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

pub fn environment_with(text: &str, cfg: &ProxyConfig) -> String {
    let mut out = strip_env_block(text);
    let url = cfg.http_proxy_url();
    out.push_str(ENV_BEGIN);
    out.push('\n');
    for (k, v) in [
        ("HTTP_PROXY", url.as_str()),
        ("HTTPS_PROXY", url.as_str()),
        ("NO_PROXY", NO_PROXY),
    ] {
        out.push_str(&format!("{k}=\"{v}\"\n{}=\"{v}\"\n", k.to_lowercase()));
    }
    out.push_str(ENV_END);
    out.push('\n');
    out
}

pub fn apply_environment(p: &SystemPaths, cfg: &ProxyConfig) -> anyhow::Result<()> {
    let path = p.environment();
    let text = read_opt(&path)?.unwrap_or_default();
    write(&path, &environment_with(&text, cfg), 0o644)
}

pub fn remove_environment(p: &SystemPaths) -> anyhow::Result<()> {
    let path = p.environment();
    if let Some(text) = read_opt(&path)? {
        let stripped = strip_env_block(&text);
        if stripped != text {
            write(&path, &stripped, 0o644)?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------ apt

pub fn apt_conf(cfg: &ProxyConfig) -> String {
    let url = cfg.http_proxy_url();
    format!(
        "// Managed by dicer-agent proxy install.\nAcquire::http::Proxy \"{url}\";\nAcquire::https::Proxy \"{url}\";\n"
    )
}

pub fn apply_apt(p: &SystemPaths, cfg: &ProxyConfig) -> anyhow::Result<()> {
    if !p.etc.join("apt/apt.conf.d").is_dir() {
        return Ok(());
    }
    write(&p.apt_conf(), &apt_conf(cfg), 0o644)
}

pub fn remove_apt(p: &SystemPaths) -> anyhow::Result<()> {
    remove_file(&p.apt_conf())
}

// ------------------------------------------------------------ docker

fn docker_present(p: &SystemPaths) -> bool {
    p.etc.join("docker").is_dir() || crate::boot::find_program("dockerd").is_some()
}

/// Merges the proxy settings into `daemon.json`. The first time, the
/// previous `proxies` value is kept in `restore`.
pub fn apply_docker(
    p: &SystemPaths,
    cfg: &ProxyConfig,
    restore: &mut Restore,
) -> anyhow::Result<bool> {
    if !docker_present(p) {
        return Ok(false);
    }
    let path = p.docker_daemon();
    let text = read_opt(&path)?;
    let mut doc: serde_json::Value = match text.as_deref().map(str::trim) {
        None | Some("") => serde_json::json!({}),
        Some(t) => serde_json::from_str(t).with_context(|| format!("parse {}", path.display()))?,
    };
    let obj = doc
        .as_object_mut()
        .with_context(|| format!("{} is not a JSON object", path.display()))?;
    if !restore.docker_merged {
        restore.docker_merged = true;
        restore.docker_proxies = obj.get("proxies").cloned().filter(|v| !v.is_null());
        restore.docker_created = text.is_none();
    }
    let url = cfg.http_proxy_url();
    obj.insert(
        "proxies".into(),
        serde_json::json!({"http-proxy": url, "https-proxy": url, "no-proxy": NO_PROXY}),
    );
    let mut out = serde_json::to_string_pretty(&doc)?;
    out.push('\n');
    if text.as_deref() != Some(out.as_str()) {
        write(&path, &out, 0o644)?;
    }
    Ok(true)
}

pub fn remove_docker(p: &SystemPaths, restore: &Restore) -> anyhow::Result<()> {
    if !restore.docker_merged {
        return Ok(());
    }
    let path = p.docker_daemon();
    let Some(text) = read_opt(&path)? else {
        return Ok(());
    };
    let Ok(mut doc) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Ok(());
    };
    let Some(obj) = doc.as_object_mut() else {
        return Ok(());
    };
    match &restore.docker_proxies {
        None => obj.remove("proxies"),
        Some(prev) => obj.insert("proxies".into(), prev.clone()),
    };
    if restore.docker_created && obj.is_empty() {
        return remove_file(&path);
    }
    let mut out = serde_json::to_string_pretty(&doc)?;
    out.push('\n');
    write(&path, &out, 0o644)
}

// ------------------------------------------------------------ DNS

pub const RESOLV_CONF: &str = "# Written by dicer-agent proxy install: DNS goes to the local DoH stub.\nnameserver 127.0.0.1\n";

fn is_resolved_stub(p: &SystemPaths) -> bool {
    let Ok(target) = std::fs::read_link(p.resolv_conf()) else {
        return false;
    };
    target.to_string_lossy().contains("systemd/resolve")
        && Command::new("systemctl")
            .args(["is-active", "--quiet", "systemd-resolved.service"])
            .status()
            .is_ok_and(|s| s.success())
}

fn saved(path: &Path) -> anyhow::Result<Saved> {
    if let Ok(target) = std::fs::read_link(path) {
        return Ok(Saved::Symlink(target));
    }
    Ok(match read_opt(path)? {
        Some(t) => Saved::Content(t),
        None => Saved::Absent,
    })
}

/// Points the resolver at the stub: through a systemd-resolved drop-in when
/// resolved owns `/etc/resolv.conf`, otherwise by rewriting the file (whose
/// previous state goes into `restore` the first time).
pub fn apply_resolver(p: &SystemPaths, restore: &mut Restore) -> anyhow::Result<()> {
    if restore.resolved_dropin || (restore.resolv_conf.is_none() && is_resolved_stub(p)) {
        let dropin =
            "# Written by dicer-agent proxy install.\n[Resolve]\nDNS=127.0.0.1\nDomains=~.\n";
        let changed = read_opt(&p.resolved_dropin())?.as_deref() != Some(dropin);
        if changed {
            write(&p.resolved_dropin(), dropin, 0o644)?;
        }
        if changed || !restore.resolved_dropin {
            restore.resolved_dropin = true;
            systemctl(&["restart", "systemd-resolved.service"])?;
        }
        return Ok(());
    }
    let path = p.resolv_conf();
    if restore.resolv_conf.is_none() {
        restore.resolv_conf = Some(saved(&path)?);
    }
    ensure_resolv_conf(p)
}

/// Rewrites `/etc/resolv.conf` to use the stub, unless it already does.
pub fn ensure_resolv_conf(p: &SystemPaths) -> anyhow::Result<()> {
    let path = p.resolv_conf();
    let is_file = std::fs::symlink_metadata(&path).is_ok_and(|m| m.file_type().is_file());
    if is_file && read_opt(&path)?.as_deref() == Some(RESOLV_CONF) {
        return Ok(());
    }
    write(&path, RESOLV_CONF, 0o644)
}

pub fn remove_resolver(p: &SystemPaths, restore: &Restore) -> anyhow::Result<()> {
    if restore.resolved_dropin {
        remove_file(&p.resolved_dropin())?;
        systemctl(&["restart", "systemd-resolved.service"])?;
    }
    let path = p.resolv_conf();
    match &restore.resolv_conf {
        None => {}
        Some(Saved::Absent) => remove_file(&path)?,
        Some(Saved::Content(t)) => write(&path, t, 0o644)?,
        Some(Saved::Symlink(target)) => {
            remove_file(&path)?;
            std::os::unix::fs::symlink(target, &path)
                .with_context(|| format!("symlink {}", path.display()))?;
        }
    }
    Ok(())
}

// ------------------------------------------------------------ systemd

pub fn unit_file(exe: &Path) -> String {
    format!(
        "[Unit]
Description=DicerVM proxy helper: transparent egress through the DicerVM proxy
Documentation=https://github.com/DicerVM/dicervm
After=network.target dicer-agent.service
Before=nss-lookup.target
Wants=nss-lookup.target

[Service]
Type=notify
ExecStart={} proxy serve
ExecReload=/bin/kill -HUP $MAINPID
Restart=always
RestartSec=1

[Install]
WantedBy=multi-user.target
",
        exe.display()
    )
}

pub fn systemctl(args: &[&str]) -> anyhow::Result<()> {
    let out = Command::new("systemctl")
        .args(args)
        .output()
        .context("run systemctl")?;
    if !out.status.success() {
        anyhow::bail!(
            "systemctl {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

pub fn unit_active() -> bool {
    Command::new("systemctl")
        .args(["is-active", "--quiet", UNIT_NAME])
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn paths(dir: &Path) -> SystemPaths {
        SystemPaths {
            etc: dir.join("etc"),
            unit_dir: dir.join("units"),
        }
    }

    fn cfg() -> ProxyConfig {
        ProxyConfig {
            proxy_ip: "192.168.223.1".parse().unwrap(),
            token: "T".into(),
            ..Default::default()
        }
    }

    #[test]
    fn environment_block_is_replaced_and_removed() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        std::fs::create_dir_all(&p.etc).unwrap();
        let orig = "PATH=\"/usr/bin\"\nFOO=1\n";
        std::fs::write(p.environment(), orig).unwrap();
        apply_environment(&p, &cfg()).unwrap();
        apply_environment(&p, &cfg()).unwrap();
        let text = std::fs::read_to_string(p.environment()).unwrap();
        assert!(text.starts_with(orig));
        assert_eq!(text.matches(ENV_BEGIN).count(), 1);
        assert!(text.contains("HTTPS_PROXY=\"http://proxy:T@192.168.223.1:3128\"\n"));
        assert!(text.contains("no_proxy=\"localhost,127.0.0.1,::1\"\n"));
        remove_environment(&p).unwrap();
        assert_eq!(std::fs::read_to_string(p.environment()).unwrap(), orig);
    }

    #[test]
    fn apt_only_with_apt() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        apply_apt(&p, &cfg()).unwrap();
        assert!(!p.apt_conf().exists());
        std::fs::create_dir_all(p.etc.join("apt/apt.conf.d")).unwrap();
        apply_apt(&p, &cfg()).unwrap();
        let text = std::fs::read_to_string(p.apt_conf()).unwrap();
        assert!(text.contains("Acquire::http::Proxy \"http://proxy:T@192.168.223.1:3128\";"));
        remove_apt(&p).unwrap();
        remove_apt(&p).unwrap();
        assert!(!p.apt_conf().exists());
    }

    #[test]
    fn docker_merge_and_restore() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        let mut r = Restore::default();
        std::fs::create_dir_all(p.etc.join("docker")).unwrap();
        let orig = r#"{"log-driver": "local", "proxies": {"http-proxy": "http://old"}}"#;
        std::fs::write(p.docker_daemon(), orig).unwrap();
        assert!(apply_docker(&p, &cfg(), &mut r).unwrap());
        assert!(apply_docker(&p, &cfg(), &mut r).unwrap());
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(p.docker_daemon()).unwrap()).unwrap();
        assert_eq!(v["log-driver"], "local");
        assert_eq!(
            v["proxies"]["https-proxy"],
            "http://proxy:T@192.168.223.1:3128"
        );
        assert_eq!(
            r.docker_proxies.as_ref().unwrap()["http-proxy"],
            "http://old"
        );
        assert!(!r.docker_created);
        remove_docker(&p, &r).unwrap();
        let v: serde_json::Value =
            serde_json::from_str(&std::fs::read_to_string(p.docker_daemon()).unwrap()).unwrap();
        assert_eq!(v, serde_json::from_str::<serde_json::Value>(orig).unwrap());

        // A file the helper created goes away again.
        std::fs::remove_file(p.docker_daemon()).unwrap();
        let mut r = Restore::default();
        apply_docker(&p, &cfg(), &mut r).unwrap();
        assert!(r.docker_created);
        remove_docker(&p, &r).unwrap();
        assert!(!p.docker_daemon().exists());
    }

    #[test]
    fn resolv_conf_saved_and_restored() {
        let dir = tempfile::tempdir().unwrap();
        let p = paths(dir.path());
        std::fs::create_dir_all(&p.etc).unwrap();
        std::fs::write(p.resolv_conf(), "nameserver 8.8.8.8\n").unwrap();
        let mut r = Restore::default();
        apply_resolver(&p, &mut r).unwrap();
        apply_resolver(&p, &mut r).unwrap();
        assert_eq!(
            std::fs::read_to_string(p.resolv_conf()).unwrap(),
            RESOLV_CONF
        );
        assert_eq!(
            r.resolv_conf,
            Some(Saved::Content("nameserver 8.8.8.8\n".into()))
        );
        remove_resolver(&p, &r).unwrap();
        assert_eq!(
            std::fs::read_to_string(p.resolv_conf()).unwrap(),
            "nameserver 8.8.8.8\n"
        );

        // A symlink (not to resolved) is put back as a symlink.
        std::fs::remove_file(p.resolv_conf()).unwrap();
        std::os::unix::fs::symlink("../run/other/resolv.conf", p.resolv_conf()).unwrap();
        let mut r = Restore::default();
        apply_resolver(&p, &mut r).unwrap();
        assert!(
            std::fs::symlink_metadata(p.resolv_conf())
                .unwrap()
                .is_file()
        );
        remove_resolver(&p, &r).unwrap();
        assert_eq!(
            std::fs::read_link(p.resolv_conf()).unwrap(),
            PathBuf::from("../run/other/resolv.conf")
        );
    }

    #[test]
    fn unit() {
        let u = unit_file(Path::new("/usr/local/bin/dicer-agent"));
        assert!(u.contains("ExecStart=/usr/local/bin/dicer-agent proxy serve\n"));
        assert!(u.contains("Type=notify"));
    }
}
