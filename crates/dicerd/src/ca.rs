//! Per-host-group certificate authorities (`ca:` in a host group).
//!
//! With `generate: true` the daemon keeps a CA for the group under
//! `<state-dir>/ca/<group>/ca.{crt,key}` (directory 0700, key 0600), creating
//! it when missing and replacing it when it expires within 7 days. Its
//! certificate, plus every `CERTIFICATE` block of the files listed in
//! `files:`, is sent to the group's VMs at boot and installed in their trust
//! store by the guest agent.

use anyhow::{Context, bail};
use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose, SanType,
};
use serde::Deserialize;
use std::{
    os::unix::fs::{DirBuilderExt, OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};
use time::{Duration, OffsetDateTime};

/// Lifetime of a generated CA.
const CA_DAYS: i64 = 3 * 365;
/// A CA expiring within this window is replaced at load.
const RENEW_DAYS: i64 = 7;
/// Default lifetime of an issued leaf certificate.
pub const LEAF_DAYS: i64 = 365;

/// The `ca:` block of a host group.
#[derive(Debug, Clone, Default, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct CaConfig {
    /// Load or create the group's own CA.
    pub generate: bool,
    /// PEM files whose certificates the VMs should trust. Relative paths are
    /// resolved against the daemon's working directory.
    pub files: Vec<String>,
}

impl CaConfig {
    pub fn is_empty(&self) -> bool {
        !self.generate && self.files.is_empty()
    }
}

/// Where a group's generated CA lives.
pub fn ca_dir(state_dir: &Path, group: &str) -> PathBuf {
    state_dir.join("ca").join(group)
}

/// A CA certificate and its private key, both PEM.
pub struct Ca {
    pub cert_pem: String,
    pub key_pem: String,
}

impl Ca {
    pub fn cert_path(dir: &Path) -> PathBuf {
        dir.join("ca.crt")
    }
    pub fn key_path(dir: &Path) -> PathBuf {
        dir.join("ca.key")
    }

    /// Creates a new self-signed CA for `group`.
    pub fn generate(group: &str) -> anyhow::Result<Self> {
        let key = KeyPair::generate().context("generate CA key")?;
        let mut params = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, group);
        dn.push(DnType::OrganizationalUnitName, "DicerVM CA");
        dn.push(DnType::OrganizationName, "DicerVM");
        params.distinguished_name = dn;
        params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        params.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::CrlSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::hours(1);
        params.not_after = now + Duration::days(CA_DAYS);
        params.serial_number = Some(random_serial());
        let cert = params.self_signed(&key).context("sign CA certificate")?;
        Ok(Self {
            cert_pem: cert.pem(),
            key_pem: key.serialize_pem(),
        })
    }

    /// Reads the CA in `dir`, if both files exist.
    pub fn load(dir: &Path) -> anyhow::Result<Option<Self>> {
        let (c, k) = (Self::cert_path(dir), Self::key_path(dir));
        if !c.exists() || !k.exists() {
            return Ok(None);
        }
        Ok(Some(Self {
            cert_pem: std::fs::read_to_string(&c)
                .with_context(|| format!("read {}", c.display()))?,
            key_pem: std::fs::read_to_string(&k)
                .with_context(|| format!("read {}", k.display()))?,
        }))
    }

    /// Writes the CA to `dir` (created 0700; key 0600, certificate 0644).
    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(dir)
            .with_context(|| format!("create {}", dir.display()))?;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
        write_file(&Self::key_path(dir), self.key_pem.as_bytes(), 0o600)?;
        write_file(&Self::cert_path(dir), self.cert_pem.as_bytes(), 0o644)?;
        Ok(())
    }

    /// Seconds until the certificate expires (negative once it has).
    pub fn seconds_left(&self) -> anyhow::Result<i64> {
        let pem = x509_parser::pem::parse_x509_pem(self.cert_pem.as_bytes())
            .map_err(|e| anyhow::anyhow!("parse CA certificate PEM: {e}"))?
            .1;
        let cert = pem
            .parse_x509()
            .map_err(|e| anyhow::anyhow!("parse CA certificate: {e}"))?;
        Ok(cert.validity().not_after.timestamp() - OffsetDateTime::now_utc().unix_timestamp())
    }

    /// Loads the CA in `dir`, creating (or, when `force` is set or it expires
    /// within 7 days, replacing) it. Returns the CA and whether it is new.
    pub fn load_or_create(dir: &Path, group: &str, force: bool) -> anyhow::Result<(Self, bool)> {
        if !force && let Some(ca) = Self::load(dir)? {
            match ca.seconds_left() {
                Ok(left) if left > RENEW_DAYS * 86400 => return Ok((ca, false)),
                Ok(_) => {
                    tracing::info!("CA for {group} expires within {RENEW_DAYS} days; renewing")
                }
                Err(e) => bail!("{}: {e:#}", Self::cert_path(dir).display()),
            }
        }
        let ca = Self::generate(group)?;
        ca.save(dir)?;
        Ok((ca, true))
    }

    /// Issues a server/client certificate for `host` (a DNS name or an IP
    /// address). Returns the certificate and key, PEM.
    pub fn issue(&self, host: &str, days: i64) -> anyhow::Result<(String, String)> {
        let ca_key = KeyPair::from_pem(&self.key_pem).context("parse CA key")?;
        let issuer =
            Issuer::from_ca_cert_pem(&self.cert_pem, ca_key).context("parse CA certificate")?;
        let san = match host.parse::<std::net::IpAddr>() {
            Ok(ip) => SanType::IpAddress(ip),
            Err(_) => SanType::DnsName(
                host.try_into()
                    .with_context(|| format!("invalid host name {host:?}"))?,
            ),
        };
        let mut params = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(DnType::CommonName, host);
        params.distinguished_name = dn;
        params.subject_alt_names = vec![san];
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![
            ExtendedKeyUsagePurpose::ServerAuth,
            ExtendedKeyUsagePurpose::ClientAuth,
        ];
        params.use_authority_key_identifier_extension = true;
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::hours(1);
        params.not_after = now + Duration::days(days);
        params.serial_number = Some(random_serial());
        let key = KeyPair::generate().context("generate key")?;
        let cert = params
            .signed_by(&key, &issuer)
            .context("sign certificate")?;
        Ok((cert.pem(), key.serialize_pem()))
    }
}

fn random_serial() -> rcgen::SerialNumber {
    let mut b: [u8; 16] = rand::random();
    b[0] &= 0x7f; // positive
    rcgen::SerialNumber::from_slice(&b)
}

fn write_file(path: &Path, data: &[u8], mode: u32) -> anyhow::Result<()> {
    use std::io::Write;
    let tmp = path.with_extension("tmp");
    let _ = std::fs::remove_file(&tmp);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(&tmp)
        .with_context(|| format!("create {}", tmp.display()))?;
    f.write_all(data)?;
    f.sync_all()?;
    std::fs::rename(&tmp, path).with_context(|| format!("write {}", path.display()))?;
    Ok(())
}

/// The CA certificates a group's VMs should trust: the generated CA (created
/// if needed) followed by every certificate in `files`. Fails when a file
/// cannot be read or holds no certificate.
pub fn group_certs(state_dir: &Path, group: &str, cfg: &CaConfig) -> anyhow::Result<Vec<String>> {
    let mut out = Vec::new();
    if cfg.generate {
        let dir = ca_dir(state_dir, group);
        let (ca, created) = Ca::load_or_create(&dir, group, false)?;
        if created {
            tracing::info!("host group {group}: created CA in {}", dir.display());
        }
        out.extend(dicer_types::boot::split_pem_certs(&ca.cert_pem));
    }
    for f in &cfg.files {
        let text = std::fs::read_to_string(f).with_context(|| format!("read CA file {f}"))?;
        let certs = dicer_types::boot::split_pem_certs(&text);
        if certs.is_empty() {
            bail!("CA file {f} holds no PEM certificate");
        }
        out.extend(certs);
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|c| seen.insert(c.clone()));
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(pem: &str) -> x509_parser::pem::Pem {
        x509_parser::pem::parse_x509_pem(pem.as_bytes()).unwrap().1
    }

    #[test]
    fn generate_issue_and_reload() {
        let d = tempfile::tempdir().unwrap();
        let dir = ca_dir(d.path(), "demo");
        let (ca, created) = Ca::load_or_create(&dir, "demo", false).unwrap();
        assert!(created);
        let mode = |p: &Path| std::fs::metadata(p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&dir), 0o700);
        assert_eq!(mode(&Ca::key_path(&dir)), 0o600);
        assert!(ca.seconds_left().unwrap() > 1000 * 86400);

        let (again, created) = Ca::load_or_create(&dir, "demo", false).unwrap();
        assert!(!created);
        assert_eq!(again.cert_pem, ca.cert_pem);
        let (forced, created) = Ca::load_or_create(&dir, "demo", true).unwrap();
        assert!(created);
        assert_ne!(forced.cert_pem, ca.cert_pem);

        let ca_pem = parse(&forced.cert_pem);
        let ca_cert = ca_pem.parse_x509().unwrap();
        assert!(ca_cert.is_ca());
        assert!(ca_cert.subject().to_string().contains("CN=demo"));

        for host in ["192.168.137.1", "proxy.internal"] {
            let (cert, key) = forced.issue(host, LEAF_DAYS).unwrap();
            assert!(key.contains("PRIVATE KEY"));
            let pem = parse(&cert);
            let leaf = pem.parse_x509().unwrap();
            assert!(!leaf.is_ca());
            assert_eq!(leaf.issuer(), ca_cert.subject());
            leaf.verify_signature(Some(ca_cert.public_key())).unwrap();
            let san = leaf.subject_alternative_name().unwrap().unwrap();
            assert_eq!(san.value.general_names.len(), 1);
        }
    }

    #[test]
    fn group_certs_combines_generated_and_files() {
        let d = tempfile::tempdir().unwrap();
        let a = Ca::generate("ext-a").unwrap();
        let b = Ca::generate("ext-b").unwrap();
        let bundle = d.path().join("bundle.pem");
        std::fs::write(
            &bundle,
            format!("{}{}{}", a.cert_pem, b.cert_pem, a.key_pem),
        )
        .unwrap();
        let cfg = CaConfig {
            generate: true,
            files: vec![bundle.display().to_string()],
        };
        let certs = group_certs(d.path(), "g", &cfg).unwrap();
        assert_eq!(certs.len(), 3);
        // Stable across calls: the generated CA is reused.
        assert_eq!(group_certs(d.path(), "g", &cfg).unwrap(), certs);

        let empty = d.path().join("empty.pem");
        std::fs::write(&empty, "nothing").unwrap();
        let bad = CaConfig {
            generate: false,
            files: vec![empty.display().to_string()],
        };
        assert!(group_certs(d.path(), "g", &bad).is_err());
        assert!(
            group_certs(d.path(), "g", &CaConfig::default())
                .unwrap()
                .is_empty()
        );
    }
}
