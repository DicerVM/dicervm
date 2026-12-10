//! Parsing of OCI / Docker image indexes, manifests and configs.

use anyhow::{Context, Result, bail};
use oci_spec::image::{ImageConfiguration, ImageIndex, ImageManifest, Os};

/// The containerd/OCI name of the host CPU architecture.
pub fn host_arch() -> &'static str {
    oci_arch(std::env::consts::ARCH)
}

/// Maps a Rust `target_arch` name to its OCI `architecture` name.
pub fn oci_arch(rust_arch: &str) -> &str {
    match rust_arch {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "386",
        "powerpc64" => "ppc64le",
        "riscv64" => "riscv64",
        "s390x" => "s390x",
        other => other,
    }
}

/// Whether a JSON document is an image index (OCI index or Docker manifest
/// list) rather than a single image manifest.
pub fn is_index(media_type: &str, json: &[u8]) -> Result<bool> {
    match media_type {
        "application/vnd.oci.image.index.v1+json"
        | "application/vnd.docker.distribution.manifest.list.v2+json" => Ok(true),
        "application/vnd.oci.image.manifest.v1+json"
        | "application/vnd.docker.distribution.manifest.v2+json" => Ok(false),
        _ => {
            // Unknown or missing media type: sniff the document.
            let v: serde_json::Value =
                serde_json::from_slice(json).context("parsing image target as JSON")?;
            Ok(v.get("manifests").is_some_and(|m| m.is_array()))
        }
    }
}

/// Picks the digest of the `linux/<arch>` manifest in an image index.
pub fn select_manifest(index_json: &[u8], arch: &str) -> Result<String> {
    let index = ImageIndex::from_reader(index_json).context("parsing image index")?;
    let mut fallback = None;
    for desc in index.manifests() {
        let Some(platform) = desc.platform() else {
            continue;
        };
        if *platform.os() != Os::Linux || platform.architecture().to_string() != arch {
            continue;
        }
        // Prefer the canonical variant for arm64 (v8) or no variant.
        match platform.variant().as_deref() {
            None | Some("") | Some("v8") => return Ok(desc.digest().to_string()),
            Some(_) => {
                fallback.get_or_insert_with(|| desc.digest().to_string());
            }
        }
    }
    fallback.with_context(|| format!("image index has no manifest for linux/{arch}"))
}

/// The parts of an image manifest needed to find its config and layers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ManifestInfo {
    pub config_digest: String,
    /// Layer blob digests, base layer first.
    pub layers: Vec<String>,
    /// Size of the config and layer blobs together (compressed), in bytes.
    pub size: u64,
}

pub fn parse_manifest(json: &[u8]) -> Result<ManifestInfo> {
    let m = ImageManifest::from_reader(json).context("parsing image manifest")?;
    Ok(ManifestInfo {
        config_digest: m.config().digest().to_string(),
        layers: m.layers().iter().map(|l| l.digest().to_string()).collect(),
        size: m.config().size() + m.layers().iter().map(|l| l.size()).sum::<u64>(),
    })
}

/// The parts of an image config needed to name its snapshots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConfigInfo {
    pub arch: String,
    /// Uncompressed layer digests, base layer first.
    pub diff_ids: Vec<String>,
}

pub fn parse_config(json: &[u8]) -> Result<ConfigInfo> {
    let c = ImageConfiguration::from_reader(json).context("parsing image config")?;
    if c.rootfs().diff_ids().is_empty() {
        bail!("image config has no layers");
    }
    Ok(ConfigInfo {
        arch: c.architecture().to_string(),
        diff_ids: c.rootfs().diff_ids().clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const D1: &str = "sha256:1111111111111111111111111111111111111111111111111111111111111111";
    const D2: &str = "sha256:2222222222222222222222222222222222222222222222222222222222222222";
    const D3: &str = "sha256:3333333333333333333333333333333333333333333333333333333333333333";
    const D4: &str = "sha256:4444444444444444444444444444444444444444444444444444444444444444";

    fn index() -> String {
        format!(
            r#"{{
  "schemaVersion": 2,
  "mediaType": "application/vnd.oci.image.index.v1+json",
  "manifests": [
    {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{D1}","size":1,"platform":{{"architecture":"amd64","os":"linux"}}}},
    {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{D2}","size":1,"platform":{{"architecture":"arm","os":"linux","variant":"v7"}}}},
    {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{D3}","size":1,"platform":{{"architecture":"arm64","os":"linux","variant":"v8"}}}},
    {{"mediaType":"application/vnd.oci.image.manifest.v1+json","digest":"{D4}","size":1,"platform":{{"architecture":"unknown","os":"unknown"}},"annotations":{{"vnd.docker.reference.type":"attestation-manifest"}}}}
  ]
}}"#
        )
    }

    #[test]
    fn arch_names() {
        assert_eq!(oci_arch("x86_64"), "amd64");
        assert_eq!(oci_arch("aarch64"), "arm64");
        assert_eq!(oci_arch("s390x"), "s390x");
    }

    #[test]
    fn selects_platform_manifest() {
        let idx = index();
        assert_eq!(select_manifest(idx.as_bytes(), "amd64").unwrap(), D1);
        assert_eq!(select_manifest(idx.as_bytes(), "arm64").unwrap(), D3);
        assert_eq!(select_manifest(idx.as_bytes(), "arm").unwrap(), D2);
        assert!(select_manifest(idx.as_bytes(), "riscv64").is_err());
    }

    #[test]
    fn detects_index() {
        let idx = index();
        assert!(is_index("application/vnd.oci.image.index.v1+json", b"").unwrap());
        assert!(!is_index("application/vnd.docker.distribution.manifest.v2+json", b"").unwrap());
        assert!(is_index("", idx.as_bytes()).unwrap());
        assert!(!is_index("", br#"{"schemaVersion":2,"layers":[]}"#).unwrap());
    }

    #[test]
    fn parses_docker_manifest_and_config() {
        let manifest = format!(
            r#"{{
  "schemaVersion": 2,
  "mediaType": "application/vnd.docker.distribution.manifest.v2+json",
  "config": {{"mediaType":"application/vnd.docker.container.image.v1+json","size":1,"digest":"{D1}"}},
  "layers": [
    {{"mediaType":"application/vnd.docker.image.rootfs.diff.tar.gzip","size":1,"digest":"{D2}"}},
    {{"mediaType":"application/vnd.oci.image.layer.v1.tar+zstd","size":1,"digest":"{D3}"}}
  ]
}}"#
        );
        let m = parse_manifest(manifest.as_bytes()).unwrap();
        assert_eq!(m.config_digest, D1);
        assert_eq!(m.layers, vec![D2, D3]);

        let config = format!(
            r#"{{"architecture":"amd64","os":"linux","config":{{}},"rootfs":{{"type":"layers","diff_ids":["{D3}","{D4}"]}}}}"#
        );
        let c = parse_config(config.as_bytes()).unwrap();
        assert_eq!(c.arch, "amd64");
        assert_eq!(c.diff_ids, vec![D3, D4]);

        let empty =
            r#"{"architecture":"amd64","os":"linux","rootfs":{"type":"layers","diff_ids":[]}}"#;
        assert!(parse_config(empty.as_bytes()).is_err());
    }
}
