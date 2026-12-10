//! Insecure registries: containerd `hosts.toml` files that let the Transfer
//! service pull from a registry over plain HTTP or TLS without
//! verification.
//!
//! The Transfer service's `RegistryResolver` has no skip-verify option, so a
//! pull from an insecure registry points its `host_dir` at a directory
//! holding `<host>/hosts.toml`, in the format of containerd's
//! `/etc/containerd/certs.d`. That directory then replaces containerd's own
//! registry config for the pull.

use anyhow::{Context, Result};
use std::path::Path;

/// `host` or `host:port`, as in an image reference.
pub fn valid_registry_host(h: &str) -> bool {
    let (host, port) = match h.rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (h, None),
    };
    !host.is_empty()
        && host.len() <= 253
        && !host.starts_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        && port.is_none_or(|p| p.parse::<u16>().is_ok_and(|p| p > 0))
}

/// The registry host of a normalised reference (`docker.io/library/x:1` →
/// `docker.io`).
pub fn registry_host(normalized: &str) -> &str {
    normalized.split('/').next().unwrap_or_default()
}

/// Whether pulls from `host` are insecure under `list` (`*` matches every
/// host).
pub fn is_insecure(list: &[String], host: &str) -> bool {
    list.iter()
        .any(|h| h == "*" || h.eq_ignore_ascii_case(host))
}

/// `hosts.toml` for `host`: HTTPS without certificate checks first, then
/// plain HTTP.
pub fn hosts_toml(host: &str) -> String {
    let server = if host == "docker.io" {
        "registry-1.docker.io"
    } else {
        host
    };
    format!(
        "# Written by DicerVM for insecure_registry.\n\
         [host.\"https://{server}\"]\n  capabilities = [\"pull\", \"resolve\"]\n  skip_verify = true\n\n\
         [host.\"http://{server}\"]\n  capabilities = [\"pull\", \"resolve\"]\n"
    )
}

/// Writes `dir/<host>/hosts.toml`.
pub fn write_hosts_toml(dir: &Path, host: &str) -> Result<()> {
    if !valid_registry_host(host) {
        anyhow::bail!("invalid registry host {host:?}");
    }
    let d = dir.join(host);
    std::fs::create_dir_all(&d).with_context(|| format!("create {}", d.display()))?;
    let f = d.join("hosts.toml");
    std::fs::write(&f, hosts_toml(host)).with_context(|| format!("write {}", f.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hosts() {
        for ok in [
            "reg.lan",
            "reg.lan:5000",
            "10.0.0.2",
            "10.0.0.2:80",
            "localhost",
        ] {
            assert!(valid_registry_host(ok), "{ok}");
        }
        for bad in [
            "",
            "http://reg",
            "reg/x",
            "reg:",
            "reg:0",
            "reg:99999",
            "..",
            "-a",
            "a b",
        ] {
            assert!(!valid_registry_host(bad), "{bad}");
        }
        assert_eq!(registry_host("reg.lan:5000/a/b:1"), "reg.lan:5000");
        let list = vec!["Reg.lan:5000".to_string()];
        assert!(is_insecure(&list, "reg.lan:5000"));
        assert!(!is_insecure(&list, "reg.lan"));
        assert!(is_insecure(&["*".into()], "ghcr.io"));
        assert!(!is_insecure(&[], "ghcr.io"));
    }

    #[test]
    fn writes_toml() {
        let dir = tempfile::tempdir().unwrap();
        write_hosts_toml(dir.path(), "reg.lan:5000").unwrap();
        let text = std::fs::read_to_string(dir.path().join("reg.lan:5000/hosts.toml")).unwrap();
        assert_eq!(
            text,
            "# Written by DicerVM for insecure_registry.\n\
             [host.\"https://reg.lan:5000\"]\n  capabilities = [\"pull\", \"resolve\"]\n  skip_verify = true\n\n\
             [host.\"http://reg.lan:5000\"]\n  capabilities = [\"pull\", \"resolve\"]\n"
        );
        assert!(hosts_toml("docker.io").contains("https://registry-1.docker.io"));
        assert!(write_hosts_toml(dir.path(), "../x").is_err());
    }
}
