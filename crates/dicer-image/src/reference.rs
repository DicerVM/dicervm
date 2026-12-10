//! Image reference normalisation, following the Docker / containerd rules
//! (`ubuntu` becomes `docker.io/library/ubuntu:latest`).

use anyhow::{Result, bail};

const DEFAULT_DOMAIN: &str = "docker.io";
const LEGACY_DEFAULT_DOMAIN: &str = "index.docker.io";
const OFFICIAL_REPO_PREFIX: &str = "library/";
const DEFAULT_TAG: &str = "latest";

/// Returns the fully qualified form of an image reference.
///
/// - A reference without a registry domain gets `docker.io`.
/// - A single-component Docker Hub repository gets `library/`.
/// - A reference with neither a tag nor a digest gets `:latest`.
///
/// The first path component is a domain when it contains `.` or `:` or is
/// `localhost`, as in the Docker reference grammar.
pub fn normalize_reference(reference: &str) -> Result<String> {
    let reference = reference.trim();
    if reference.is_empty() {
        bail!("empty image reference");
    }
    if reference.chars().any(char::is_whitespace) {
        bail!("invalid image reference {reference:?}: contains whitespace");
    }
    if reference.contains("://") {
        bail!("invalid image reference {reference:?}: must not contain a URL scheme");
    }

    // Split off a digest first: `name[:tag]@sha256:...`.
    let (name_and_tag, digest) = match reference.split_once('@') {
        Some((n, d)) => {
            if !d.contains(':') {
                bail!("invalid image reference {reference:?}: malformed digest");
            }
            (n, Some(d))
        }
        None => (reference, None),
    };

    // A tag is a `:` after the last `/` (a `:` before it belongs to a
    // registry port).
    let last_slash = name_and_tag.rfind('/').map_or(0, |i| i + 1);
    let (name, tag) = match name_and_tag[last_slash..].rfind(':') {
        Some(i) => {
            let i = last_slash + i;
            (&name_and_tag[..i], Some(&name_and_tag[i + 1..]))
        }
        None => (name_and_tag, None),
    };
    if name.is_empty() || name.starts_with('/') || name.ends_with('/') || name.contains("//") {
        bail!("invalid image reference {reference:?}: malformed repository name");
    }
    if tag.is_some_and(str::is_empty) {
        bail!("invalid image reference {reference:?}: empty tag");
    }

    let (domain, remainder) = match name.split_once('/') {
        Some((first, rest))
            if first.contains('.') || first.contains(':') || first == "localhost" =>
        {
            (first, rest)
        }
        _ => (DEFAULT_DOMAIN, name),
    };
    let domain = if domain == LEGACY_DEFAULT_DOMAIN {
        DEFAULT_DOMAIN
    } else {
        domain
    };
    if remainder.chars().any(|c| c.is_ascii_uppercase()) {
        bail!("invalid image reference {reference:?}: repository name must be lowercase");
    }

    let mut out = String::with_capacity(reference.len() + 24);
    out.push_str(domain);
    out.push('/');
    if domain == DEFAULT_DOMAIN && !remainder.contains('/') {
        out.push_str(OFFICIAL_REPO_PREFIX);
    }
    out.push_str(remainder);
    match (tag, digest) {
        (Some(t), _) => {
            out.push(':');
            out.push_str(t);
        }
        (None, None) => {
            out.push(':');
            out.push_str(DEFAULT_TAG);
        }
        (None, Some(_)) => {}
    }
    if let Some(d) = digest {
        out.push('@');
        out.push_str(d);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::normalize_reference as n;

    #[test]
    fn docker_hub_short_names() {
        assert_eq!(n("ubuntu").unwrap(), "docker.io/library/ubuntu:latest");
        assert_eq!(n("ubuntu:24.04").unwrap(), "docker.io/library/ubuntu:24.04");
        assert_eq!(
            n("alexellis/foo").unwrap(),
            "docker.io/alexellis/foo:latest"
        );
        assert_eq!(
            n("docker.io/ubuntu").unwrap(),
            "docker.io/library/ubuntu:latest"
        );
        assert_eq!(
            n("index.docker.io/library/ubuntu:22.04").unwrap(),
            "docker.io/library/ubuntu:22.04"
        );
    }

    #[test]
    fn other_registries() {
        assert_eq!(
            n("ghcr.io/openfaasltd/slicer-systemd:5.10").unwrap(),
            "ghcr.io/openfaasltd/slicer-systemd:5.10"
        );
        assert_eq!(n("quay.io/foo/bar").unwrap(), "quay.io/foo/bar:latest");
        assert_eq!(n("localhost/img").unwrap(), "localhost/img:latest");
        assert_eq!(
            n("localhost:5000/img").unwrap(),
            "localhost:5000/img:latest"
        );
        assert_eq!(n("registry:5000/a/b:v1").unwrap(), "registry:5000/a/b:v1");
    }

    #[test]
    fn digests() {
        let d = "sha256:0000000000000000000000000000000000000000000000000000000000000000";
        assert_eq!(
            n(&format!("ubuntu@{d}")).unwrap(),
            format!("docker.io/library/ubuntu@{d}")
        );
        assert_eq!(
            n(&format!("ubuntu:24.04@{d}")).unwrap(),
            format!("docker.io/library/ubuntu:24.04@{d}")
        );
    }

    #[test]
    fn rejects_garbage() {
        for bad in [
            "",
            "  ",
            "a b",
            "Ubuntu",
            "ubuntu:",
            "/ubuntu",
            "ubuntu/",
            "a//b",
            "https://x/y",
            "x@nodigest",
        ] {
            assert!(n(bad).is_err(), "{bad:?} should be rejected");
        }
    }
}
