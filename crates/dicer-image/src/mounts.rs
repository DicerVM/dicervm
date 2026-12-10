//! Conversion of snapshot mounts to a block device for the VM root disk.

use std::path::PathBuf;

use anyhow::{Result, bail};

/// The parts of a containerd mount the root-disk conversion needs.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MountInfo {
    pub kind: String,
    pub source: String,
    pub options: Vec<String>,
}

/// Returns the block device (or disk image file) backing a snapshot.
///
/// - `devmapper` returns one mount whose source is a thin device such as
///   `/dev/mapper/dicer-thinpool-snap-3`.
/// - `blockfile` returns one `loop` mount whose source is a raw disk image
///   file; a hypervisor can use that file as a drive directly.
///
/// Other snapshotters (overlayfs, native) give directories, not disks, and are
/// rejected, as flintlock does for its microVM root volumes.
pub fn mounts_to_device(snapshotter: &str, mounts: &[MountInfo]) -> Result<PathBuf> {
    let [mount] = mounts else {
        bail!(
            "snapshotter {snapshotter} returned {} mounts, expected exactly one",
            mounts.len()
        );
    };
    if mount.source.is_empty() {
        bail!("snapshotter {snapshotter} returned a mount with no source");
    }
    match snapshotter {
        "devmapper" => {
            if !mount.source.starts_with("/dev/") {
                bail!(
                    "devmapper mount source {:?} is not a device path",
                    mount.source
                );
            }
            Ok(PathBuf::from(&mount.source))
        }
        "blockfile" => {
            if !mount.source.starts_with('/') {
                bail!("blockfile mount source {:?} is not absolute", mount.source);
            }
            Ok(PathBuf::from(&mount.source))
        }
        other => bail!(
            "snapshotter {other} does not provide block devices (mount type {}); use devmapper",
            mount.kind
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn m(kind: &str, source: &str) -> MountInfo {
        MountInfo {
            kind: kind.into(),
            source: source.into(),
            options: vec![],
        }
    }

    #[test]
    fn devmapper_device() {
        let dev = mounts_to_device(
            "devmapper",
            &[m("ext4", "/dev/mapper/dicer-thinpool-snap-7")],
        )
        .unwrap();
        assert_eq!(dev, PathBuf::from("/dev/mapper/dicer-thinpool-snap-7"));
    }

    #[test]
    fn blockfile_image() {
        let dev = mounts_to_device(
            "blockfile",
            &[m("ext4", "/var/lib/containerd/blockfile/snapshots/4")],
        )
        .unwrap();
        assert_eq!(
            dev,
            PathBuf::from("/var/lib/containerd/blockfile/snapshots/4")
        );
    }

    #[test]
    fn rejects_bad_mounts() {
        assert!(mounts_to_device("devmapper", &[]).is_err());
        assert!(
            mounts_to_device("devmapper", &[m("ext4", "/dev/a"), m("ext4", "/dev/b")]).is_err()
        );
        assert!(mounts_to_device("devmapper", &[m("ext4", "")]).is_err());
        assert!(mounts_to_device("devmapper", &[m("ext4", "relative")]).is_err());
        assert!(mounts_to_device("overlayfs", &[m("overlay", "overlay")]).is_err());
        assert!(mounts_to_device("native", &[m("bind", "/var/lib/x")]).is_err());
    }
}
