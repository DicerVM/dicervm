//! OCI chain ID computation.

use anyhow::{Result, bail};
use sha2::{Digest, Sha256};

/// Computes the chain ID of a stack of layers from their diff IDs (lowest
/// layer first), per the OCI image spec:
///
/// ```text
/// ChainID(L0)     = DiffID(L0)
/// ChainID(L0..Ln) = sha256(ChainID(L0..Ln-1) + " " + DiffID(Ln))
/// ```
///
/// The chain ID is the name containerd gives the committed snapshot of the
/// top layer when it unpacks an image.
pub fn chain_id<S: AsRef<str>>(diff_ids: &[S]) -> Result<String> {
    let mut iter = diff_ids.iter().map(AsRef::as_ref);
    let Some(first) = iter.next() else {
        bail!("cannot compute the chain ID of an image with no layers");
    };
    validate_digest(first)?;
    let mut chain = first.to_owned();
    for diff_id in iter {
        validate_digest(diff_id)?;
        let mut hasher = Sha256::new();
        hasher.update(chain.as_bytes());
        hasher.update(b" ");
        hasher.update(diff_id.as_bytes());
        chain = format!("sha256:{}", hex(&hasher.finalize()));
    }
    Ok(chain)
}

fn validate_digest(d: &str) -> Result<()> {
    let Some((algo, hex)) = d.split_once(':') else {
        bail!("malformed digest {d:?}");
    };
    if algo.is_empty() || hex.is_empty() || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("malformed digest {d:?}");
    }
    Ok(())
}

fn hex(bytes: &[u8]) -> String {
    use std::fmt::Write;
    bytes
        .iter()
        .fold(String::with_capacity(bytes.len() * 2), |mut s, b| {
            let _ = write!(s, "{b:02x}");
            s
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: &str = "sha256:a3ed95caeb02ffe68cdd9fd84406680ae93d633cb16422d00e8a7c22955b46d4";
    const B: &str = "sha256:2c40b0526b6358710fd09e7b8c022429268cc61703b4777e528ac9d469a07ca1";

    #[test]
    fn single_layer_is_its_diff_id() {
        assert_eq!(chain_id(&[A]).unwrap(), A);
    }

    #[test]
    fn two_layers() {
        let mut h = Sha256::new();
        h.update(format!("{A} {B}"));
        let want = format!("sha256:{}", hex(&h.finalize()));
        assert_eq!(chain_id(&[A, B]).unwrap(), want);
    }

    #[test]
    fn known_vectors() {
        // Computed independently with `printf '%s %s' $prev $diff | sha256sum`.
        assert_eq!(
            chain_id(&[A, B]).unwrap(),
            "sha256:0a31f6a668b5b78e3b52570e0e108aad709da52857ebd163b98ee3c282f36987"
        );
        assert_eq!(
            chain_id(&[A, B, A]).unwrap(),
            "sha256:ff97b0265ef8eb7f11478e302bcd12fb21feb9b26cc311878366bfb55cd22a89"
        );
    }

    #[test]
    fn rejects_empty_and_malformed() {
        assert!(chain_id::<&str>(&[]).is_err());
        assert!(chain_id(&["nope"]).is_err());
        assert!(chain_id(&[A, "sha256:xyz"]).is_err());
    }
}
