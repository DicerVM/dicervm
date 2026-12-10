//! Inspection and clean-up for the `dicer image` and `dicer disk` admin
//! commands: listing and removing images, and listing root disks.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use containerd_client::services::v1::snapshots::{
    ListSnapshotsRequest, MountsRequest, UsageRequest, snapshots_client::SnapshotsClient,
};
use containerd_client::services::v1::{
    DeleteImageRequest, ListImagesRequest, images_client::ImagesClient,
};
use tonic::Code;

use super::ImageService;
use crate::mounts::{MountInfo, mounts_to_device};
use crate::{manifest, normalize_reference};

/// What a snapshot is, as containerd reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SnapshotKind {
    View,
    Active,
    Committed,
    Unknown,
}

/// One snapshot in the configured snapshotter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SnapshotInfo {
    pub name: String,
    /// Empty for a base snapshot.
    pub parent: String,
    pub kind: SnapshotKind,
}

/// An image in the image store, for `dicer image list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImageInfo {
    pub reference: String,
    /// Digest of the image's target (index or manifest).
    pub digest: String,
    /// Creation time in seconds since the epoch, when containerd has one.
    pub created: Option<i64>,
    /// Compressed size of the host platform's config and layers.
    pub size: Option<u64>,
    /// Chain ID of the host platform's layers: the snapshot root disks are
    /// prepared on. `None` when the image could not be inspected (see
    /// `error`).
    pub chain_id: Option<String>,
    /// Whether the chain ID snapshot exists in the snapshotter.
    pub unpacked: bool,
    /// Snapshots other than image layers that are built on this image: VM
    /// root disks (`dicer/<key>`), commits (`dicer/commit/<name>`) and any
    /// other active snapshots. An image with users is in use.
    pub users: Vec<String>,
    /// Why the image could not be inspected.
    pub error: Option<String>,
}

impl ImageInfo {
    /// Whether removing the image is known to be safe: it could be inspected
    /// and nothing is built on it.
    pub fn is_unused(&self) -> bool {
        self.error.is_none() && self.users.is_empty()
    }
}

/// A VM root disk (`dicer/<key>` snapshot), for `dicer disk list`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiskInfo {
    /// The disk key: the VM's hostname.
    pub key: String,
    /// The snapshot key, `dicer/<key>`.
    pub snapshot: String,
    /// The snapshot it was prepared on: an image chain ID or a commit.
    pub parent: String,
    /// Block device, when containerd reports one.
    pub device: Option<PathBuf>,
    /// Bytes the snapshot uses on top of its parent, when the snapshotter
    /// reports it.
    pub usage: Option<u64>,
}

/// Snapshots made by unpacking image layers are named by their chain ID.
fn is_layer_snapshot(name: &str) -> bool {
    name.starts_with("sha256:")
}

/// Every snapshot that is not an image layer and has `chain_id` among its
/// ancestors, sorted. Cycles in broken metadata end the walk.
pub fn snapshot_users(chain_id: &str, snapshots: &[SnapshotInfo]) -> Vec<String> {
    let parents: HashMap<&str, &str> = snapshots
        .iter()
        .map(|s| (s.name.as_str(), s.parent.as_str()))
        .collect();
    let mut users: Vec<String> = snapshots
        .iter()
        .filter(|s| !is_layer_snapshot(&s.name))
        .filter(|s| {
            let mut seen = HashSet::new();
            let mut cur = s.parent.as_str();
            while !cur.is_empty() && seen.insert(cur) {
                if cur == chain_id {
                    return true;
                }
                cur = parents.get(cur).copied().unwrap_or("");
            }
            false
        })
        .map(|s| s.name.clone())
        .collect();
    users.sort();
    users
}

/// The root disk key of a snapshot name, when it is one: `dicer/<key>`
/// without further slashes.
pub fn disk_key(snapshot: &str) -> Option<&str> {
    snapshot
        .strip_prefix("dicer/")
        .filter(|k| !k.is_empty() && !k.contains('/'))
}

impl ImageService {
    /// All snapshots in the configured snapshotter.
    pub async fn list_snapshots(&self) -> Result<Vec<SnapshotInfo>> {
        let mut stream = SnapshotsClient::new(self.ctx.channel.clone())
            .list(self.ctx.request(
                ListSnapshotsRequest {
                    snapshotter: self.cfg.snapshotter.clone(),
                    filters: vec![],
                },
                None,
            )?)
            .await
            .context("listing snapshots")?
            .into_inner();
        let mut out = Vec::new();
        while let Some(msg) = stream.message().await.context("listing snapshots")? {
            for i in msg.info {
                let kind = match i.kind {
                    1 => SnapshotKind::View,
                    2 => SnapshotKind::Active,
                    3 => SnapshotKind::Committed,
                    _ => SnapshotKind::Unknown,
                };
                out.push(SnapshotInfo {
                    name: i.name,
                    parent: i.parent,
                    kind,
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    /// All images in the namespace, with the snapshots that depend on them.
    pub async fn list_images(&self) -> Result<Vec<ImageInfo>> {
        let images = ImagesClient::new(self.ctx.channel.clone())
            .list(
                self.ctx
                    .request(ListImagesRequest { filters: vec![] }, None)?,
            )
            .await
            .context("listing images")?
            .into_inner()
            .images;
        let snapshots = self.list_snapshots().await?;
        let names: HashSet<&str> = snapshots.iter().map(|s| s.name.as_str()).collect();
        let arch = manifest::host_arch();
        let mut out = Vec::with_capacity(images.len());
        for img in images {
            let created = img.created_at.as_ref().map(|t| t.seconds);
            let Some(target) = img.target else {
                out.push(ImageInfo {
                    reference: img.name,
                    digest: String::new(),
                    created,
                    size: None,
                    chain_id: None,
                    unpacked: false,
                    users: vec![],
                    error: Some("image has no target".into()),
                });
                continue;
            };
            let resolved = match self
                .resolve_manifest(&target.media_type, &target.digest, arch)
                .await
            {
                Ok((m, c)) => crate::chain_id(&c.diff_ids).map(|id| (m.size, id)),
                Err(e) => Err(e),
            };
            let info = match resolved {
                Ok((size, chain_id)) => ImageInfo {
                    unpacked: names.contains(chain_id.as_str()),
                    users: snapshot_users(&chain_id, &snapshots),
                    reference: img.name,
                    digest: target.digest,
                    created,
                    size: Some(size),
                    chain_id: Some(chain_id),
                    error: None,
                },
                Err(e) => ImageInfo {
                    reference: img.name,
                    digest: target.digest,
                    created,
                    size: None,
                    chain_id: None,
                    unpacked: false,
                    users: vec![],
                    error: Some(format!("{e:#}")),
                },
            };
            out.push(info);
        }
        out.sort_by(|a, b| a.reference.cmp(&b.reference));
        Ok(out)
    }

    /// Removes an image from the image store and has containerd collect the
    /// content and unpacked snapshots nothing else references.
    ///
    /// Without `force` this refuses images that root disks or commits are
    /// built on, and images that cannot be inspected. Even with `force` the
    /// disks themselves are never touched: their leases keep the snapshots
    /// they are built on.
    pub async fn remove_image(&self, reference: &str, force: bool) -> Result<()> {
        let images = self.list_images().await?;
        let wanted = normalize_reference(reference).unwrap_or_else(|_| reference.to_owned());
        let Some(img) = images
            .iter()
            .find(|i| i.reference == wanted || i.reference == reference)
        else {
            bail!("image {reference} not found");
        };
        if !force {
            if let Some(e) = &img.error {
                bail!(
                    "cannot tell whether {} is in use ({e}); pass --force to remove it anyway",
                    img.reference
                );
            }
            if !img.users.is_empty() {
                bail!(
                    "{} is in use by {}; remove those VMs or commits first, or pass --force",
                    img.reference,
                    img.users.join(", ")
                );
            }
        }
        let res = ImagesClient::new(self.ctx.channel.clone())
            .delete(self.ctx.request(
                DeleteImageRequest {
                    name: img.reference.clone(),
                    sync: true,
                    target: None,
                },
                None,
            )?)
            .await;
        if let Err(s) = res
            && s.code() != Code::NotFound
        {
            return Err(s).with_context(|| format!("removing image {}", img.reference));
        }
        Ok(())
    }

    /// The VM root disks (`dicer/<key>` snapshots), sorted by key.
    pub async fn list_root_disks(&self) -> Result<Vec<DiskInfo>> {
        let snapshots = self.list_snapshots().await?;
        let mut out = Vec::new();
        for s in snapshots {
            if s.kind != SnapshotKind::Active {
                continue;
            }
            let Some(key) = disk_key(&s.name) else {
                continue;
            };
            let device = self.snapshot_device(&s.name).await.ok();
            let usage = SnapshotsClient::new(self.ctx.channel.clone())
                .usage(self.ctx.request(
                    UsageRequest {
                        snapshotter: self.cfg.snapshotter.clone(),
                        key: s.name.clone(),
                    },
                    None,
                )?)
                .await
                .ok()
                .map(|r| r.into_inner().size)
                .filter(|n| *n >= 0)
                .map(|n| n as u64);
            out.push(DiskInfo {
                key: key.to_owned(),
                snapshot: s.name.clone(),
                parent: s.parent,
                device,
                usage,
            });
        }
        Ok(out)
    }

    /// The block device (or disk file) of the root disk `key`, which must
    /// exist.
    pub async fn root_disk_device(&self, key: &str) -> Result<PathBuf> {
        crate::validate_name("root disk key", key)?;
        let snapshot = crate::disk_snapshot_key(key);
        if !self.snapshot_exists(&snapshot).await? {
            bail!("no root disk for {key}");
        }
        self.snapshot_device(&snapshot).await
    }

    async fn snapshot_device(&self, snapshot: &str) -> Result<PathBuf> {
        let mounts = SnapshotsClient::new(self.ctx.channel.clone())
            .mounts(self.ctx.request(
                MountsRequest {
                    snapshotter: self.cfg.snapshotter.clone(),
                    key: snapshot.to_owned(),
                },
                None,
            )?)
            .await
            .with_context(|| format!("getting mounts of snapshot {snapshot}"))?
            .into_inner()
            .mounts;
        let mounts: Vec<MountInfo> = mounts
            .into_iter()
            .map(|m| MountInfo {
                kind: m.r#type,
                source: m.source,
                options: m.options,
            })
            .collect();
        mounts_to_device(&self.cfg.snapshotter, &mounts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn snap(name: &str, parent: &str, kind: SnapshotKind) -> SnapshotInfo {
        SnapshotInfo {
            name: name.into(),
            parent: parent.into(),
            kind,
        }
    }

    #[test]
    fn users_follow_ancestry() {
        use SnapshotKind::*;
        let snaps = vec![
            snap("sha256:base", "", Committed),
            snap("sha256:img1", "sha256:base", Committed),
            snap("sha256:img2", "sha256:base", Committed),
            snap("dicer/vm-1", "sha256:img1", Active),
            snap("dicer/commit/c1", "sha256:img1", Committed),
            snap("dicer/vm-2", "dicer/commit/c1", Active),
            snap("default/3/extract-1", "sha256:img2", Active),
        ];
        assert_eq!(
            snapshot_users("sha256:img1", &snaps),
            vec!["dicer/commit/c1", "dicer/vm-1", "dicer/vm-2"]
        );
        // Unpacking in progress counts as a use, to be safe.
        assert_eq!(
            snapshot_users("sha256:img2", &snaps),
            vec!["default/3/extract-1"]
        );
        // The shared base is used through both images' disks, but images
        // themselves are not users.
        assert_eq!(snapshot_users("sha256:base", &snaps).len(), 4);
        assert!(snapshot_users("sha256:other", &snaps).is_empty());
    }

    #[test]
    fn users_survive_cycles() {
        let snaps = vec![
            snap("a", "b", SnapshotKind::Active),
            snap("b", "a", SnapshotKind::Active),
        ];
        assert_eq!(snapshot_users("sha256:x", &snaps), Vec::<String>::new());
    }

    #[test]
    fn disk_keys() {
        assert_eq!(disk_key("dicer/vm-1"), Some("vm-1"));
        assert_eq!(disk_key("dicer/commit/x"), None);
        assert_eq!(disk_key("dicer/"), None);
        assert_eq!(disk_key("sha256:abc"), None);
    }

    #[test]
    fn unused_needs_inspection() {
        let mut i = ImageInfo {
            reference: "r".into(),
            digest: "d".into(),
            created: None,
            size: None,
            chain_id: Some("c".into()),
            unpacked: true,
            users: vec![],
            error: None,
        };
        assert!(i.is_unused());
        i.error = Some("boom".into());
        assert!(!i.is_unused());
        i.error = None;
        i.users.push("dicer/vm-1".into());
        assert!(!i.is_unused());
    }
}
