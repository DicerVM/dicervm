//! Sealed state files: AES-256-GCM with a random data key that is itself
//! encrypted ("wrapped") with the master key from the seal key file.
//!
//! File layout (JSON):
//! `{"version":1,"cipher":"aes-256-gcm","key_nonce":B64,"wrapped_key":B64,"nonce":B64,"ciphertext":B64}`

use aes_gcm::{
    Aes256Gcm, Key, Nonce,
    aead::{Aead, KeyInit},
};
use anyhow::{Context, bail};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use serde::{Deserialize, Serialize};
use std::path::Path;

/// Go's crypto/cipher wording, which the troubleshooting docs quote.
const AUTH_FAILED: &str = "cipher: message authentication failed";

#[derive(Serialize, Deserialize)]
struct SealedFile {
    version: u32,
    cipher: String,
    key_nonce: String,
    wrapped_key: String,
    nonce: String,
    ciphertext: String,
}

/// Holds the unwrapped data key and its wrapped form.
pub struct Sealer {
    data_key: [u8; 32],
    key_nonce: [u8; 12],
    wrapped_key: Vec<u8>,
}

impl std::fmt::Debug for Sealer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Sealer")
    }
}

fn cipher(key: &[u8; 32]) -> Aes256Gcm {
    Aes256Gcm::new(Key::<Aes256Gcm>::from_slice(key))
}

/// Reads the 32-byte master key (64 hex digits, or 32 raw bytes). When the
/// file is missing and `create` is set, writes a new random key (0600).
pub fn load_master_key(path: &Path, create: bool) -> anyhow::Result<[u8; 32]> {
    match std::fs::read(path) {
        Ok(raw) => {
            parse_master_key(&raw).with_context(|| format!("seal key file {}", path.display()))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound && create => {
            let key: [u8; 32] = rand::random();
            let hex: String = key.iter().map(|b| format!("{b:02x}")).collect();
            if let Some(dir) = path.parent() {
                crate::state::create_private_dir(dir)?;
            }
            crate::state::write_atomic(path, format!("{hex}\n").as_bytes())?;
            tracing::info!("wrote new seal key to {}", path.display());
            Ok(key)
        }
        Err(e) => Err(e).with_context(|| format!("read seal key file {}", path.display())),
    }
}

fn parse_master_key(raw: &[u8]) -> anyhow::Result<[u8; 32]> {
    let text = std::str::from_utf8(raw).map(str::trim).unwrap_or("");
    if text.len() == 64 && text.bytes().all(|b| b.is_ascii_hexdigit()) {
        let mut key = [0u8; 32];
        for (i, k) in key.iter_mut().enumerate() {
            *k = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16)?;
        }
        return Ok(key);
    }
    if raw.len() == 32 {
        return Ok(raw.try_into().unwrap());
    }
    bail!("expected 64 hex digits or 32 raw bytes")
}

impl Sealer {
    /// A sealer with a fresh random data key.
    pub fn new(master: &[u8; 32]) -> anyhow::Result<Self> {
        let data_key: [u8; 32] = rand::random();
        let key_nonce: [u8; 12] = rand::random();
        let wrapped_key = cipher(master)
            .encrypt(Nonce::from_slice(&key_nonce), data_key.as_slice())
            .map_err(|_| anyhow::anyhow!("wrap data key"))?;
        Ok(Self {
            data_key,
            key_nonce,
            wrapped_key,
        })
    }

    /// Opens a sealed file. Returns the sealer (to keep the same data key
    /// for later writes) and the plaintext.
    pub fn open(master: &[u8; 32], sealed: &[u8]) -> anyhow::Result<(Self, Vec<u8>)> {
        let f: SealedFile = serde_json::from_slice(sealed).context("parse sealed file")?;
        if f.version != 1 || f.cipher != "aes-256-gcm" {
            bail!(
                "unsupported sealed file version {} ({})",
                f.version,
                f.cipher
            );
        }
        let key_nonce: [u8; 12] = B64
            .decode(&f.key_nonce)?
            .try_into()
            .map_err(|_| anyhow::anyhow!("bad key nonce"))?;
        let wrapped_key = B64.decode(&f.wrapped_key)?;
        let data_key: [u8; 32] = cipher(master)
            .decrypt(Nonce::from_slice(&key_nonce), wrapped_key.as_slice())
            .map_err(|_| anyhow::anyhow!("unwrap data key: {AUTH_FAILED}"))?
            .try_into()
            .map_err(|_| anyhow::anyhow!("unwrap data key: bad length"))?;
        let nonce = B64.decode(&f.nonce)?;
        if nonce.len() != 12 {
            bail!("bad nonce");
        }
        let plain = cipher(&data_key)
            .decrypt(
                Nonce::from_slice(&nonce),
                B64.decode(&f.ciphertext)?.as_slice(),
            )
            .map_err(|_| anyhow::anyhow!("decrypt state: {AUTH_FAILED}"))?;
        Ok((
            Self {
                data_key,
                key_nonce,
                wrapped_key,
            },
            plain,
        ))
    }

    /// Encrypts `plain` with the data key and a fresh nonce.
    pub fn seal(&self, plain: &[u8]) -> anyhow::Result<Vec<u8>> {
        let nonce: [u8; 12] = rand::random();
        let ct = cipher(&self.data_key)
            .encrypt(Nonce::from_slice(&nonce), plain)
            .map_err(|_| anyhow::anyhow!("encrypt state"))?;
        let f = SealedFile {
            version: 1,
            cipher: "aes-256-gcm".into(),
            key_nonce: B64.encode(self.key_nonce),
            wrapped_key: B64.encode(&self.wrapped_key),
            nonce: B64.encode(nonce),
            ciphertext: B64.encode(ct),
        };
        Ok(serde_json::to_vec_pretty(&f)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_wrong_key() {
        let mk: [u8; 32] = rand::random();
        let s = Sealer::new(&mk).unwrap();
        let sealed = s.seal(b"{\"hello\":1}").unwrap();
        assert!(!String::from_utf8_lossy(&sealed).contains("hello"));
        let (s2, plain) = Sealer::open(&mk, &sealed).unwrap();
        assert_eq!(plain, b"{\"hello\":1}");
        // The data key is kept across writes.
        let again = s2.seal(b"x").unwrap();
        assert_eq!(Sealer::open(&mk, &again).unwrap().1, b"x");

        let other: [u8; 32] = rand::random();
        let err = Sealer::open(&other, &sealed).unwrap_err().to_string();
        assert_eq!(
            err,
            "unwrap data key: cipher: message authentication failed"
        );
    }

    #[test]
    fn master_key_file() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("proxy/mk");
        assert!(load_master_key(&p, false).is_err());
        let k = load_master_key(&p, true).unwrap();
        assert_eq!(load_master_key(&p, false).unwrap(), k);
        use std::os::unix::fs::PermissionsExt;
        let mode = std::fs::metadata(&p).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        std::fs::write(&p, [7u8; 32]).unwrap();
        assert_eq!(load_master_key(&p, false).unwrap(), [7u8; 32]);
        std::fs::write(&p, "short").unwrap();
        assert!(load_master_key(&p, false).is_err());
    }
}
