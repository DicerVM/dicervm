//! Guest trust store: CA certificates from the host group's `ca:` config.
//!
//! Each CA is written to `/usr/local/share/ca-certificates/dicer-<short>.crt`,
//! where `<short>` is the first 12 hex digits of the SHA-256 of its DER
//! encoding, and `update-ca-certificates` is run when anything changed. All
//! installed CAs are also concatenated into `/runner/ca.crt`, the path
//! SlicerVM documents for runtimes that ignore the system store
//! (`NODE_EXTRA_CA_CERTS`, `REQUESTS_CA_BUNDLE`). Installs only ever add:
//! removing a CA is an explicit `dicer-agent ca remove`.

use anyhow::{Context, bail};
use dicer_types::boot::split_pem_certs;
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

const PREFIX: &str = "dicer-";
/// Length of the short ID.
pub const SHORT_LEN: usize = 12;

/// Where CAs are installed.
#[derive(Debug, Clone)]
pub struct CaPaths {
    /// `/usr/local/share/ca-certificates`.
    pub dir: PathBuf,
    /// `/runner/ca.crt`.
    pub bundle: PathBuf,
    /// Run `update-ca-certificates` after a change.
    pub update_store: bool,
}

impl Default for CaPaths {
    fn default() -> Self {
        Self {
            dir: "/usr/local/share/ca-certificates".into(),
            bundle: "/runner/ca.crt".into(),
            update_store: true,
        }
    }
}

/// One installed CA.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
pub struct CaInfo {
    pub short: String,
    pub subject: String,
    pub issuer: String,
    /// RFC 3339.
    pub not_before: String,
    /// RFC 3339.
    pub not_after: String,
    pub path: String,
    #[serde(skip)]
    pub pem: String,
}

/// A parsed certificate: its short ID and details.
fn inspect(pem: &str) -> anyhow::Result<(String, CaInfo)> {
    let (_, p) = x509_parser::pem::parse_x509_pem(pem.as_bytes())
        .map_err(|e| anyhow::anyhow!("invalid PEM: {e}"))?;
    let cert = p
        .parse_x509()
        .map_err(|e| anyhow::anyhow!("invalid certificate: {e}"))?;
    let short = hex::encode(Sha256::digest(&p.contents))[..SHORT_LEN].to_string();
    let time = |t: &x509_parser::time::ASN1Time| {
        chrono::DateTime::from_timestamp(t.timestamp(), 0)
            .map(|d| d.format("%Y-%m-%dT%H:%M:%SZ").to_string())
            .unwrap_or_default()
    };
    let info = CaInfo {
        short: short.clone(),
        subject: cert.subject().to_string(),
        issuer: cert.issuer().to_string(),
        not_before: time(&cert.validity().not_before),
        not_after: time(&cert.validity().not_after),
        path: String::new(),
        pem: pem.to_string(),
    };
    Ok((short, info))
}

impl CaPaths {
    fn file(&self, short: &str) -> PathBuf {
        self.dir.join(format!("{PREFIX}{short}.crt"))
    }

    /// Installs every certificate in `pems` (PEM text, possibly several
    /// blocks each) that is not installed yet. Returns how many were added.
    pub fn install(&self, pems: &[String]) -> anyhow::Result<usize> {
        let mut added = 0;
        let mut errors = Vec::new();
        for cert in pems.iter().flat_map(|p| split_pem_certs(p)) {
            let short = match inspect(&cert) {
                Ok((s, _)) => s,
                Err(e) => {
                    errors.push(format!("{e:#}"));
                    continue;
                }
            };
            let path = self.file(&short);
            if std::fs::read_to_string(&path).ok().as_deref() == Some(cert.as_str()) {
                continue;
            }
            std::fs::create_dir_all(&self.dir)
                .with_context(|| format!("create {}", self.dir.display()))?;
            crate::boot::write_atomic(&path, cert.as_bytes(), 0o644, None)?;
            added += 1;
        }
        if added > 0 || !self.bundle.exists() {
            self.refresh(false)?;
        }
        if !errors.is_empty() {
            bail!(
                "{} certificate(s) skipped: {}",
                errors.len(),
                errors.join("; ")
            );
        }
        Ok(added)
    }

    /// Installed CAs, sorted by short ID.
    pub fn list(&self) -> anyhow::Result<Vec<CaInfo>> {
        let mut out = Vec::new();
        let rd = match std::fs::read_dir(&self.dir) {
            Ok(rd) => rd,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(out),
            Err(e) => return Err(e).with_context(|| format!("read {}", self.dir.display())),
        };
        for e in rd.flatten() {
            let name = e.file_name().to_string_lossy().into_owned();
            if !name.starts_with(PREFIX) || !name.ends_with(".crt") {
                continue;
            }
            let Ok(pem) = std::fs::read_to_string(e.path()) else {
                continue;
            };
            match inspect(&pem) {
                Ok((_, mut info)) => {
                    info.path = e.path().display().to_string();
                    out.push(info);
                }
                Err(err) => tracing::warn!("{}: {err:#}", e.path().display()),
            }
        }
        out.sort_by(|a, b| a.short.cmp(&b.short));
        Ok(out)
    }

    /// The installed CA whose short ID starts with `id` (at least 4 hex
    /// digits, and unambiguous).
    pub fn find(&self, id: &str) -> anyhow::Result<CaInfo> {
        let id = id.trim().to_ascii_lowercase();
        if id.len() < 4 {
            bail!("give at least 4 characters of the short ID");
        }
        let mut hits: Vec<CaInfo> = self
            .list()?
            .into_iter()
            .filter(|c| c.short.starts_with(&id))
            .collect();
        match hits.len() {
            0 => bail!("no installed CA matches {id:?}"),
            1 => Ok(hits.remove(0)),
            n => bail!("{n} installed CAs match {id:?}; give more characters"),
        }
    }

    /// Removes one installed CA.
    pub fn remove(&self, id: &str) -> anyhow::Result<CaInfo> {
        let ca = self.find(id)?;
        std::fs::remove_file(&ca.path).with_context(|| format!("remove {}", ca.path))?;
        self.refresh(true)?;
        Ok(ca)
    }

    /// Removes every CA DicerVM installed. Returns how many.
    pub fn wipe(&self) -> anyhow::Result<usize> {
        let all = self.list()?;
        for ca in &all {
            std::fs::remove_file(&ca.path).with_context(|| format!("remove {}", ca.path))?;
        }
        self.refresh(true)?;
        Ok(all.len())
    }

    /// Rewrites the bundle and updates the system store.
    fn refresh(&self, removed: bool) -> anyhow::Result<()> {
        let bundle: String = self.list()?.into_iter().map(|c| c.pem).collect();
        if bundle.is_empty() {
            let _ = std::fs::remove_file(&self.bundle);
        } else {
            if let Some(d) = self.bundle.parent() {
                std::fs::create_dir_all(d).with_context(|| format!("create {}", d.display()))?;
            }
            crate::boot::write_atomic(&self.bundle, bundle.as_bytes(), 0o644, None)?;
        }
        if self.update_store {
            update_ca_certificates(removed)?;
        }
        Ok(())
    }
}

fn update_ca_certificates(fresh: bool) -> anyhow::Result<()> {
    let Some(prog) = crate::process::DEFAULT_PATH
        .split(':')
        .map(|d| Path::new(d).join("update-ca-certificates"))
        .find(|p| p.is_file())
    else {
        bail!("update-ca-certificates is not installed (package ca-certificates)");
    };
    let mut cmd = std::process::Command::new(prog);
    if fresh {
        cmd.arg("--fresh");
    }
    let out = cmd.output().context("run update-ca-certificates")?;
    if !out.status.success() {
        bail!(
            "update-ca-certificates: {}: {}",
            out.status,
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(())
}

/// Text table for `ca list`.
pub fn table(cas: &[CaInfo]) -> String {
    let w = cas
        .iter()
        .map(|c| c.subject.len())
        .max()
        .unwrap_or(0)
        .max("SUBJECT".len());
    let mut s = format!("{:<13} {:<w$}  NOT_AFTER\n", "SHORT", "SUBJECT");
    for c in cas {
        s.push_str(&format!(
            "{:<13} {:<w$}  {}\n",
            c.short,
            c.subject,
            c.not_after.get(..10).unwrap_or(&c.not_after)
        ));
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;

    // Throwaway self-signed CAs (CN=dicer-test-a / -b), valid ten years.
    const CA_A: &str = include_str!("../tests/data/ca-a.pem");
    const CA_B: &str = include_str!("../tests/data/ca-b.pem");

    fn paths(d: &Path) -> CaPaths {
        CaPaths {
            dir: d.join("ca-certificates"),
            bundle: d.join("runner/ca.crt"),
            update_store: false,
        }
    }

    #[test]
    fn install_list_remove_wipe() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        assert!(p.list().unwrap().is_empty());
        let both = format!("{CA_A}{CA_B}");
        assert_eq!(p.install(std::slice::from_ref(&both)).unwrap(), 2);
        // Idempotent.
        assert_eq!(p.install(&[CA_A.to_string(), both]).unwrap(), 0);
        let list = p.list().unwrap();
        assert_eq!(list.len(), 2);
        for c in &list {
            assert_eq!(c.short.len(), SHORT_LEN);
            assert!(Path::new(&c.path).exists());
        }
        assert!(list.iter().any(|c| c.subject.contains("CN=dicer-test-a")));
        let bundle = std::fs::read_to_string(&p.bundle).unwrap();
        assert_eq!(bundle.matches("BEGIN CERTIFICATE").count(), 2);
        assert!(table(&list).starts_with("SHORT"));

        let a = list
            .iter()
            .find(|c| c.subject.contains("dicer-test-a"))
            .unwrap();
        assert_eq!(p.find(&a.short[..6]).unwrap().short, a.short);
        assert!(p.find("abc").is_err());
        assert!(p.find("ffffffff").is_err());
        p.remove(&a.short).unwrap();
        assert_eq!(p.list().unwrap().len(), 1);
        assert_eq!(
            std::fs::read_to_string(&p.bundle)
                .unwrap()
                .matches("BEGIN CERTIFICATE")
                .count(),
            1
        );
        assert_eq!(p.wipe().unwrap(), 1);
        assert!(p.list().unwrap().is_empty());
        assert!(!p.bundle.exists());
    }

    #[test]
    fn bad_certificates_are_reported() {
        let d = tempfile::tempdir().unwrap();
        let p = paths(d.path());
        let bad = "-----BEGIN CERTIFICATE-----\nAAAA\n-----END CERTIFICATE-----\n";
        assert!(p.install(&[format!("{bad}{CA_A}")]).is_err());
        // The good one is still installed.
        assert_eq!(p.list().unwrap().len(), 1);
    }
}
