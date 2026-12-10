//! containerd image pull and devmapper root disks for DicerVM.
//!
//! This is a port of the approach of flintlock's containerd image service:
//!
//! - Images are pulled and unpacked into a snapshotter (devmapper by default)
//!   in one call to containerd's **Transfer** service (containerd 2.x), from
//!   an `OCIRegistry` source to an `ImageStore` destination.
//! - A VM root disk is a writable snapshot `Prepare`d on top of the image's
//!   chain ID. With devmapper its mount source is a thin block device such as
//!   `/dev/mapper/dicer-thinpool-snap-12`, which is handed to the hypervisor.
//! - Each root disk is held by a containerd lease `dicer/<key>` so the garbage
//!   collector leaves it alone, as flintlock does with `flintlock/<owner>`.
//! - Files (such as a kernel) are read from the image's layer blobs in the
//!   content store, newest layer first, without mounting anything.
//!
//! Everything lives in the containerd namespace given in [`ImageConfig`]
//! (`dicer` by default).

mod digest;
mod layers;
mod manifest;
mod mounts;
mod reference;
mod registry;
mod resize;
mod service;

pub use digest::chain_id;
pub use layers::{NotFound, find_in_layers, normalize_path, resolve_symlink};
pub use manifest::{host_arch, oci_arch};
pub use mounts::{MountInfo, mounts_to_device};
pub use reference::normalize_reference;
pub use registry::{hosts_toml, is_insecure, registry_host, valid_registry_host};
pub use resize::TooSmall;
pub use service::ImageService;
pub use service::admin::{
    DiskInfo, ImageInfo, SnapshotInfo, SnapshotKind, disk_key, snapshot_users,
};

use std::path::PathBuf;

/// The default containerd socket.
pub const DEFAULT_SOCKET: &str = "/run/containerd/containerd.sock";
/// The default containerd namespace for DicerVM's images and snapshots.
pub const DEFAULT_NAMESPACE: &str = "dicer";
/// The default snapshotter for root disks.
pub const DEFAULT_SNAPSHOTTER: &str = "devmapper";

/// Connection settings for containerd.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageConfig {
    /// Path to containerd's gRPC socket.
    pub socket: PathBuf,
    /// containerd namespace that holds the images, snapshots and leases.
    pub namespace: String,
    /// Snapshotter to unpack images into and create root disks with.
    /// Must give block devices: `devmapper` (default) or `blockfile`.
    pub snapshotter: String,
    /// Registries pulled from over HTTPS without certificate checks or
    /// plain HTTP: `host[:port]`, or `*` for every registry.
    pub insecure_registries: Vec<String>,
    /// Directory for the `hosts.toml` files of insecure registries; it must
    /// be readable by containerd.
    pub hosts_dir: PathBuf,
}

impl Default for ImageConfig {
    fn default() -> Self {
        Self {
            socket: PathBuf::from(DEFAULT_SOCKET),
            namespace: DEFAULT_NAMESPACE.to_owned(),
            snapshotter: DEFAULT_SNAPSHOTTER.to_owned(),
            insecure_registries: Vec::new(),
            hosts_dir: PathBuf::new(),
        }
    }
}

/// An image that is present in the content store and unpacked into the
/// configured snapshotter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PulledImage {
    /// Fully qualified reference, e.g. `docker.io/library/ubuntu:latest`.
    pub reference: String,
    /// Digest of the image's target (index or manifest), as `ctr images ls`
    /// shows it.
    pub digest: String,
    /// Chain ID of the image's layers: the name of the committed snapshot the
    /// root disks are prepared on.
    pub chain_id: String,
    /// OCI architecture of the unpacked platform (`amd64`, `arm64`).
    pub arch: String,
}

/// A writable snapshot used as a VM's root disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootDisk {
    /// The caller's key for the disk (not the snapshot key).
    pub key: String,
    /// Block device (devmapper) or raw disk image file (blockfile).
    pub device: PathBuf,
}

/// The containerd lease that holds a root disk: `dicer/<key>`.
pub fn disk_lease_id(key: &str) -> String {
    format!("dicer/{key}")
}

/// The snapshot key of a root disk: `dicer/<key>`.
pub fn disk_snapshot_key(key: &str) -> String {
    format!("dicer/{key}")
}

/// The containerd lease that holds a committed disk: `dicer/commit/<name>`.
pub fn commit_lease_id(name: &str) -> String {
    format!("dicer/commit/{name}")
}

/// The snapshot name of a committed disk: `dicer/commit/<name>`.
pub fn commit_snapshot_name(name: &str) -> String {
    format!("dicer/commit/{name}")
}

/// Checks a root disk key or commit name: non-empty, at most 128 bytes, and
/// only `[A-Za-z0-9._-]`. Forbidding `/` keeps `dicer/<key>` and
/// `dicer/commit/<name>` from colliding.
pub fn validate_name(what: &str, name: &str) -> anyhow::Result<()> {
    if name.is_empty() || name.len() > 128 {
        anyhow::bail!("{what} must be 1 to 128 characters long");
    }
    if name == "." || name == ".." {
        anyhow::bail!("{what} {name:?} is not allowed");
    }
    if !name
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
    {
        anyhow::bail!("{what} {name:?} may only contain letters, digits, '.', '_' and '-'");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(disk_lease_id("vm-1"), "dicer/vm-1");
        assert_eq!(disk_snapshot_key("vm-1"), "dicer/vm-1");
        assert_eq!(commit_lease_id("snap"), "dicer/commit/snap");
        assert_eq!(commit_snapshot_name("snap"), "dicer/commit/snap");
        for ok in ["vm-1", "a", "host_2.root", "ABC"] {
            validate_name("key", ok).unwrap();
        }
        for bad in [
            "",
            ".",
            "..",
            "a/b",
            "commit/x",
            "a b",
            "ü",
            &"x".repeat(129),
        ] {
            assert!(validate_name("key", bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn default_config() {
        let c = ImageConfig::default();
        assert_eq!(c.socket, PathBuf::from("/run/containerd/containerd.sock"));
        assert_eq!(c.namespace, "dicer");
        assert_eq!(c.snapshotter, "devmapper");
    }
}
