//! Certificates: the proxy's own listener certificate and the per-host
//! leaves used to intercept TLS, both issued by the host group's CA.

use anyhow::Context;
use rcgen::{
    CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose, SanType,
};
use rustls::{
    ServerConfig,
    crypto::CryptoProvider,
    pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName},
    server::{ClientHello, ResolvesServerCert},
    sign::CertifiedKey,
};
use std::{
    collections::HashMap,
    net::IpAddr,
    path::Path,
    sync::{Arc, Mutex},
    time::{Duration as StdDuration, Instant},
};
use time::{Duration, OffsetDateTime};

/// Lifetime of an interception leaf; it is reissued well before.
const LEAF_DAYS: i64 = 30;
/// Leaves are kept this long in the cache.
const LEAF_CACHE_TTL: StdDuration = StdDuration::from_secs(24 * 3600);
const LEAF_CACHE_MAX: usize = 4096;
/// Lifetime of the proxy's listener certificate.
const PROXY_CERT_DAYS: i64 = 365;

/// The ring provider: rcgen already uses ring, and aws-lc-rs would add a
/// C/cmake build. It lacks the post-quantum key exchange, hence the
/// deprecation note in rustls 0.23.48.
#[allow(deprecated)]
pub fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

/// The host group CA.
pub struct Ca {
    issuer: Issuer<'static, KeyPair>,
    cert_der: CertificateDer<'static>,
    cert_pem: String,
}

impl Ca {
    pub fn from_pem(cert_pem: &str, key_pem: &str) -> anyhow::Result<Self> {
        let key = KeyPair::from_pem(key_pem).context("parse CA key")?;
        let issuer = Issuer::from_ca_cert_pem(cert_pem, key).context("parse CA certificate")?;
        let der = rustls_pemfile_first_cert(cert_pem)?;
        Ok(Self {
            issuer,
            cert_der: der,
            cert_pem: cert_pem.to_string(),
        })
    }

    pub fn cert_der(&self) -> &CertificateDer<'static> {
        &self.cert_der
    }

    /// Issues a server certificate for `names` (DNS names or IP addresses).
    /// Returns the certificate DER and the PKCS#8 key DER.
    pub fn issue(&self, names: &[String], days: i64) -> anyhow::Result<(Vec<u8>, Vec<u8>)> {
        let mut params = CertificateParams::default();
        let mut dn = DistinguishedName::new();
        dn.push(
            DnType::CommonName,
            names.first().map(String::as_str).unwrap_or("dicer-proxy"),
        );
        params.distinguished_name = dn;
        for n in names {
            params.subject_alt_names.push(match n.parse::<IpAddr>() {
                Ok(ip) => SanType::IpAddress(ip),
                Err(_) => SanType::DnsName(
                    n.as_str()
                        .try_into()
                        .with_context(|| format!("invalid host name {n:?}"))?,
                ),
            });
        }
        params.is_ca = IsCa::ExplicitNoCa;
        params.key_usages = vec![
            KeyUsagePurpose::DigitalSignature,
            KeyUsagePurpose::KeyEncipherment,
        ];
        params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
        params.use_authority_key_identifier_extension = true;
        let now = OffsetDateTime::now_utc();
        params.not_before = now - Duration::hours(1);
        params.not_after = now + Duration::days(days);
        let mut serial: [u8; 16] = rand::random();
        serial[0] &= 0x7f;
        params.serial_number = Some(rcgen::SerialNumber::from_slice(&serial));
        let key = KeyPair::generate().context("generate key")?;
        let cert = params
            .signed_by(&key, &self.issuer)
            .context("sign certificate")?;
        Ok((cert.der().to_vec(), key.serialize_der()))
    }

    fn certified_key(&self, cert: Vec<u8>, key: Vec<u8>) -> anyhow::Result<Arc<CertifiedKey>> {
        let key = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key));
        let signing = provider()
            .key_provider
            .load_private_key(key)
            .context("load key")?;
        Ok(Arc::new(CertifiedKey::new(
            vec![CertificateDer::from(cert), self.cert_der.clone()],
            signing,
        )))
    }
}

fn rustls_pemfile_first_cert(pem: &str) -> anyhow::Result<CertificateDer<'static>> {
    let (_, p) = x509_parser::pem::parse_x509_pem(pem.as_bytes())
        .map_err(|e| anyhow::anyhow!("parse certificate PEM: {e}"))?;
    Ok(CertificateDer::from(p.contents))
}

fn pem(label: &str, der: &[u8]) -> String {
    use base64::{Engine, engine::general_purpose::STANDARD};
    let b = STANDARD.encode(der);
    let mut out = format!("-----BEGIN {label}-----\n");
    for chunk in b.as_bytes().chunks(64) {
        out.push_str(std::str::from_utf8(chunk).unwrap());
        out.push('\n');
    }
    out.push_str(&format!("-----END {label}-----\n"));
    out
}

/// Server config for a given certificate, offering only HTTP/1.1 when
/// `alpn` is set.
pub fn server_config(ck: Arc<CertifiedKey>, alpn: bool) -> anyhow::Result<Arc<ServerConfig>> {
    #[derive(Debug)]
    struct One(Arc<CertifiedKey>);
    impl ResolvesServerCert for One {
        fn resolve(&self, _: ClientHello<'_>) -> Option<Arc<CertifiedKey>> {
            Some(self.0.clone())
        }
    }
    let mut cfg = ServerConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_no_client_auth()
        .with_cert_resolver(Arc::new(One(ck)));
    if alpn {
        cfg.alpn_protocols = vec![b"http/1.1".to_vec()];
    }
    Ok(Arc::new(cfg))
}

/// Loads the listener certificate and key from `crt` and `key`, or issues
/// new ones when they are missing, were not issued by `ca`, lack one of `names`, or expire
/// within 7 days.
pub fn proxy_cert(
    ca: &Ca,
    crt: &Path,
    key: &Path,
    names: &[String],
) -> anyhow::Result<Arc<CertifiedKey>> {
    if let (Ok(c), Ok(k)) = (std::fs::read_to_string(crt), std::fs::read_to_string(key))
        && cert_still_good(ca, &c, names)
        && let Ok(kp) = KeyPair::from_pem(&k)
    {
        let der = rustls_pemfile_first_cert(&c)?;
        return ca.certified_key(der.to_vec(), kp.serialize_der());
    }
    let (c, k) = ca.issue(names, PROXY_CERT_DAYS)?;
    let mut chain = pem("CERTIFICATE", &c);
    chain.push_str(&ca.cert_pem);
    crate::state::write_atomic(key, pem("PRIVATE KEY", &k).as_bytes())?;
    crate::state::write_atomic(crt, chain.as_bytes())?;
    std::fs::set_permissions(crt, std::os::unix::fs::PermissionsExt::from_mode(0o644))?;
    tracing::info!(
        "issued proxy certificate for {} in {}",
        names.join(", "),
        crt.display()
    );
    ca.certified_key(c, k)
}

fn cert_still_good(ca: &Ca, pem_text: &str, names: &[String]) -> bool {
    let Ok((_, p)) = x509_parser::pem::parse_x509_pem(pem_text.as_bytes()) else {
        return false;
    };
    let Ok(cert) = p.parse_x509() else {
        return false;
    };
    let Ok((_, ca_cert)) = x509_parser::parse_x509_certificate(ca.cert_der()) else {
        return false;
    };
    if cert.verify_signature(Some(ca_cert.public_key())).is_err() {
        return false;
    }
    let left = cert.validity().not_after.timestamp() - OffsetDateTime::now_utc().unix_timestamp();
    if left < 7 * 86400 {
        return false;
    }
    let Ok(Some(san)) = cert.subject_alternative_name() else {
        return false;
    };
    use x509_parser::extensions::GeneralName;
    let have: Vec<String> = san
        .value
        .general_names
        .iter()
        .filter_map(|g| match g {
            GeneralName::DNSName(d) => Some(d.to_ascii_lowercase()),
            GeneralName::IPAddress(b) => match b.len() {
                4 => Some(IpAddr::from(<[u8; 4]>::try_from(*b).ok()?).to_string()),
                16 => Some(IpAddr::from(<[u8; 16]>::try_from(*b).ok()?).to_string()),
                _ => None,
            },
            _ => None,
        })
        .collect();
    names.iter().all(|n| have.contains(&n.to_ascii_lowercase()))
}

/// Issues and caches interception leaves.
pub struct LeafCache {
    ca: Arc<Ca>,
    cache: Mutex<HashMap<String, (Instant, Arc<CertifiedKey>)>>,
}

impl LeafCache {
    pub fn new(ca: Arc<Ca>) -> Self {
        Self {
            ca,
            cache: Mutex::new(HashMap::new()),
        }
    }

    /// The leaf for `host`, issuing one if needed.
    pub fn get(&self, host: &str) -> anyhow::Result<Arc<CertifiedKey>> {
        let host = host.to_ascii_lowercase();
        if let Some((at, ck)) = self.cache.lock().unwrap().get(&host)
            && at.elapsed() < LEAF_CACHE_TTL
        {
            return Ok(ck.clone());
        }
        let (c, k) = self.ca.issue(std::slice::from_ref(&host), LEAF_DAYS)?;
        let ck = self.ca.certified_key(c, k)?;
        let mut cache = self.cache.lock().unwrap();
        if cache.len() >= LEAF_CACHE_MAX {
            cache.clear();
        }
        cache.insert(host, (Instant::now(), ck.clone()));
        Ok(ck)
    }
}

/// Whether `s` can be used as a TLS server name.
pub fn valid_server_name(s: &str) -> bool {
    ServerName::try_from(s.to_string()).is_ok()
}

/// Client config for upstream connections: native roots, or exactly
/// `roots` when given.
pub fn upstream_client_config(
    roots: Option<&[CertificateDer<'static>]>,
) -> anyhow::Result<rustls::ClientConfig> {
    let mut store = rustls::RootCertStore::empty();
    match roots {
        Some(r) => {
            for c in r {
                store.add(c.clone()).context("add upstream root")?;
            }
        }
        None => {
            let res = rustls_native_certs::load_native_certs();
            for e in &res.errors {
                tracing::warn!("loading system CA certificates: {e}");
            }
            let (ok, _bad) = store.add_parsable_certificates(res.certs);
            if ok == 0 {
                anyhow::bail!("no system CA certificates found for verifying upstream servers");
            }
        }
    }
    // ALPN (http/1.1) is set by the hyper-rustls connector.
    Ok(rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()?
        .with_root_certificates(store)
        .with_no_client_auth())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn test_ca() -> Ca {
        let key = KeyPair::generate().unwrap();
        let mut p = CertificateParams::default();
        p.is_ca = IsCa::Ca(rcgen::BasicConstraints::Unconstrained);
        p.key_usages = vec![
            KeyUsagePurpose::KeyCertSign,
            KeyUsagePurpose::DigitalSignature,
        ];
        let c = p.self_signed(&key).unwrap();
        Ca::from_pem(&c.pem(), &key.serialize_pem()).unwrap()
    }

    #[test]
    fn proxy_cert_reused_until_names_change() {
        let d = tempfile::tempdir().unwrap();
        let ca = test_ca();
        let (crt, key) = (d.path().join("p.crt"), d.path().join("p.key"));
        let names = vec!["192.168.222.1".to_string(), "proxy.local".to_string()];
        let a = proxy_cert(&ca, &crt, &key, &names).unwrap();
        let b = proxy_cert(&ca, &crt, &key, &names).unwrap();
        assert_eq!(a.cert[0], b.cert[0]);
        let c = proxy_cert(&ca, &crt, &key, &names[..1]).unwrap();
        assert_eq!(a.cert[0], c.cert[0]);
        let more = vec!["10.0.0.1".to_string()];
        let e = proxy_cert(&ca, &crt, &key, &more).unwrap();
        assert_ne!(a.cert[0], e.cert[0]);
        // Another CA: reissued.
        let f = proxy_cert(&test_ca(), &crt, &key, &more).unwrap();
        assert_ne!(e.cert[0], f.cert[0]);
    }

    #[test]
    fn leaves_are_cached() {
        let l = LeafCache::new(Arc::new(test_ca()));
        let a = l.get("Example.com").unwrap();
        let b = l.get("example.com").unwrap();
        assert!(Arc::ptr_eq(&a, &b));
        l.get("10.1.2.3").unwrap();
    }
}
