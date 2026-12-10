//! The containerd-backed [`ImageService`].

pub(crate) mod admin;

use std::collections::HashMap;
use std::fs;
use std::io::{self, Read, Write};
use std::path::Path;

use anyhow::{Context, Result, bail};
use containerd_client::services::v1::snapshots::{
    CommitSnapshotRequest, MountsRequest, PrepareSnapshotRequest, RemoveSnapshotRequest,
    StatSnapshotRequest, snapshots_client::SnapshotsClient,
};
use containerd_client::services::v1::{
    AddResourceRequest, CreateRequest, DeleteRequest, GetImageRequest, ReadContentRequest,
    Resource, TransferOptions, TransferRequest, content_client::ContentClient,
    images_client::ImagesClient, leases_client::LeasesClient, transfer_client::TransferClient,
};
use containerd_client::to_any;
use containerd_client::types::Platform;
use containerd_client::types::transfer::{
    ImageStore, OciRegistry, RegistryResolver, UnpackConfiguration,
};
use tonic::metadata::MetadataValue;
use tonic::transport::Channel;
use tonic::{Code, Request, Status};

use crate::manifest::{self, ManifestInfo};
use crate::mounts::{MountInfo, mounts_to_device};
use crate::{
    ImageConfig, PulledImage, RootDisk, commit_lease_id, commit_snapshot_name, disk_lease_id,
    disk_snapshot_key, layers, normalize_reference, validate_name,
};

/// Largest index / manifest / config document read into memory.
const MAX_JSON_BLOB: i64 = 16 << 20;
/// Label put on every snapshot DicerVM creates.
const LABEL_KEY: &str = "dicer/key";

/// Namespace-aware request builder shared with blocking tasks.
#[derive(Clone)]
struct Ctx {
    channel: Channel,
    namespace: MetadataValue<tonic::metadata::Ascii>,
}

impl Ctx {
    fn request<T>(&self, msg: T, lease: Option<&str>) -> Result<Request<T>> {
        let mut req = Request::new(msg);
        let md = req.metadata_mut();
        md.insert("containerd-namespace", self.namespace.clone());
        if let Some(lease) = lease {
            md.insert(
                "containerd-lease",
                lease
                    .parse()
                    .with_context(|| format!("invalid lease id {lease:?}"))?,
            );
        }
        Ok(req)
    }
}

/// Pulls images and manages VM root disks through containerd.
pub struct ImageService {
    ctx: Ctx,
    cfg: ImageConfig,
}

impl std::fmt::Debug for ImageService {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImageService")
            .field("cfg", &self.cfg)
            .finish()
    }
}

fn is_code<T>(r: &std::result::Result<T, Status>, code: Code) -> bool {
    matches!(r, Err(s) if s.code() == code)
}

impl ImageService {
    /// Connects to containerd's socket.
    pub async fn connect(cfg: ImageConfig) -> Result<Self> {
        if cfg.namespace.is_empty()
            || !cfg
                .namespace
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
        {
            bail!("invalid containerd namespace {:?}", cfg.namespace);
        }
        if cfg.snapshotter.is_empty() {
            bail!("no snapshotter configured");
        }
        let namespace = cfg
            .namespace
            .parse()
            .context("invalid containerd namespace")?;
        let channel = containerd_client::connect(&cfg.socket)
            .await
            .with_context(|| format!("connecting to containerd at {}", cfg.socket.display()))?;
        Ok(Self {
            ctx: Ctx { channel, namespace },
            cfg,
        })
    }

    /// The configuration this service was created with.
    pub fn config(&self) -> &ImageConfig {
        &self.cfg
    }

    /// Pulls `reference` for the host's architecture and unpacks it into the
    /// configured snapshotter. Does nothing beyond a lookup when the image is
    /// already present and unpacked.
    pub async fn pull(&self, reference: &str) -> Result<PulledImage> {
        let reference = normalize_reference(reference)?;
        if let Some(img) = self.get_image(&reference).await?
            && self.snapshot_exists(&img.chain_id).await?
        {
            tracing::debug!(%reference, chain_id = %img.chain_id, "image already unpacked");
            return Ok(img);
        }

        let arch = manifest::host_arch();
        tracing::info!(%reference, %arch, snapshotter = %self.cfg.snapshotter, "pulling image");
        let platform = Platform {
            os: "linux".into(),
            architecture: arch.into(),
            variant: String::new(),
            os_version: String::new(),
        };
        let source = OciRegistry {
            reference: reference.clone(),
            resolver: self.resolver(&reference)?,
        };
        let destination = ImageStore {
            name: reference.clone(),
            platforms: vec![platform.clone()],
            unpacks: vec![UnpackConfiguration {
                platform: Some(platform),
                snapshotter: self.cfg.snapshotter.clone(),
            }],
            ..Default::default()
        };
        let req = TransferRequest {
            source: Some(to_any(&source)),
            destination: Some(to_any(&destination)),
            options: Some(TransferOptions::default()),
        };
        TransferClient::new(self.ctx.channel.clone())
            .transfer(self.ctx.request(req, None)?)
            .await
            .with_context(|| format!("pulling {reference}"))?;

        let img = self.get_image(&reference).await?.with_context(|| {
            format!("{reference} is missing from the image store after the pull")
        })?;
        if !self.snapshot_exists(&img.chain_id).await? {
            bail!(
                "{reference} was pulled but its snapshot {} is not in the {} snapshotter",
                img.chain_id,
                self.cfg.snapshotter
            );
        }
        Ok(img)
    }

    /// A resolver reading `hosts_dir` when the reference's registry is
    /// insecure.
    fn resolver(&self, reference: &str) -> Result<Option<RegistryResolver>> {
        let host = crate::registry_host(reference);
        if !crate::is_insecure(&self.cfg.insecure_registries, host) {
            return Ok(None);
        }
        if self.cfg.hosts_dir.as_os_str().is_empty() {
            bail!("insecure registry {host}: no hosts_dir configured");
        }
        // containerd resolves relative paths against its own directory.
        let dir = std::path::absolute(&self.cfg.hosts_dir).context("hosts_dir")?;
        crate::registry::write_hosts_toml(&dir, host)?;
        tracing::debug!(%host, "insecure registry");
        Ok(Some(RegistryResolver {
            host_dir: dir.to_string_lossy().into_owned(),
            ..Default::default()
        }))
    }

    /// Looks an image up in the image store without pulling it. Returns
    /// `None` when the image is not there. The image may not be unpacked.
    pub async fn get_image(&self, reference: &str) -> Result<Option<PulledImage>> {
        let reference = normalize_reference(reference)?;
        let res = ImagesClient::new(self.ctx.channel.clone())
            .get(self.ctx.request(
                GetImageRequest {
                    name: reference.clone(),
                },
                None,
            )?)
            .await;
        if is_code(&res, Code::NotFound) {
            return Ok(None);
        }
        let image = res
            .with_context(|| format!("looking up image {reference}"))?
            .into_inner()
            .image
            .with_context(|| format!("containerd returned no image for {reference}"))?;
        let target = image
            .target
            .with_context(|| format!("image {reference} has no target"))?;

        let arch = manifest::host_arch();
        let (_, config) = self
            .resolve_manifest(&target.media_type, &target.digest, arch)
            .await?;
        Ok(Some(PulledImage {
            reference,
            digest: target.digest,
            chain_id: crate::chain_id(&config.diff_ids)?,
            arch: config.arch,
        }))
    }

    /// Creates the writable snapshot `key` on top of the image and returns its
    /// block device. Returns the existing disk when `key` was already
    /// prepared from the same image.
    ///
    /// `size` (bytes, 0 for the snapshotter's default) is the smallest size
    /// the disk may have; see `resize.rs`. A disk is never smaller than the
    /// filesystem on it, and a `size` below the snapshotter's base size is an
    /// error for a new disk.
    pub async fn prepare_root_disk(
        &self,
        img: &PulledImage,
        key: &str,
        size: u64,
    ) -> Result<RootDisk> {
        self.prepare(key, &img.chain_id, size).await
    }

    /// Removes the root disk `key` and its lease. Succeeds when it does not
    /// exist.
    pub async fn remove_root_disk(&self, key: &str) -> Result<()> {
        validate_name("root disk key", key)?;
        self.remove_snapshot(&disk_snapshot_key(key))
            .await
            .with_context(|| format!("removing root disk {key}"))?;
        self.delete_lease(&disk_lease_id(key)).await
    }

    /// Commits the root disk `key` to the named, read-only snapshot `name`,
    /// from which new root disks can be prepared with
    /// [`prepare_from_commit`](Self::prepare_from_commit).
    ///
    /// The active snapshot is consumed: the VM using `key` must be stopped,
    /// and `key` no longer exists afterwards.
    pub async fn commit_root_disk(&self, key: &str, name: &str) -> Result<()> {
        validate_name("root disk key", key)?;
        validate_name("commit name", name)?;
        let lease = commit_lease_id(name);
        let snapshot = commit_snapshot_name(name);
        self.ensure_lease(&lease).await?;
        let res = SnapshotsClient::new(self.ctx.channel.clone())
            .commit(self.ctx.request(
                CommitSnapshotRequest {
                    snapshotter: self.cfg.snapshotter.clone(),
                    name: snapshot.clone(),
                    key: disk_snapshot_key(key),
                    labels: HashMap::from([(LABEL_KEY.to_owned(), name.to_owned())]),
                },
                Some(&lease),
            )?)
            .await;
        if let Err(status) = res {
            if status.code() != Code::AlreadyExists {
                // Do not leave an empty lease behind for a failed commit.
                if !self.snapshot_exists(&snapshot).await.unwrap_or(true) {
                    let _ = self.delete_lease(&lease).await;
                }
            }
            return Err(status).with_context(|| format!("committing root disk {key} as {name}"));
        }
        // containerd adds the new snapshot to the request's lease, but make
        // sure of it: the commit must outlive the disk it came from.
        LeasesClient::new(self.ctx.channel.clone())
            .add_resource(self.ctx.request(
                AddResourceRequest {
                    id: lease.clone(),
                    resource: Some(Resource {
                        id: snapshot,
                        r#type: format!("snapshots/{}", self.cfg.snapshotter),
                    }),
                },
                None,
            )?)
            .await
            .with_context(|| format!("adding commit {name} to lease {lease}"))?;
        // The active snapshot is gone, so is the need for its lease.
        self.delete_lease(&disk_lease_id(key)).await
    }

    /// Creates the writable snapshot `key` on top of the committed snapshot
    /// `name` and returns its block device. `size` is as for
    /// [`prepare_root_disk`](Self::prepare_root_disk); the disk keeps the
    /// commit's size when that is larger.
    pub async fn prepare_from_commit(&self, name: &str, key: &str, size: u64) -> Result<RootDisk> {
        validate_name("commit name", name)?;
        self.prepare(key, &commit_snapshot_name(name), size).await
    }

    /// Removes the committed snapshot `name` and its lease. Succeeds when it
    /// does not exist; fails while root disks prepared from it remain.
    pub async fn remove_commit(&self, name: &str) -> Result<()> {
        validate_name("commit name", name)?;
        self.remove_snapshot(&commit_snapshot_name(name))
            .await
            .with_context(|| format!("removing commit {name}"))?;
        self.delete_lease(&commit_lease_id(name)).await
    }

    /// Copies the file at `path_in_image` out of the image's layers to
    /// `dest`, following symlinks and honouring whiteouts. The file is written
    /// to a temporary file next to `dest` and renamed into place.
    pub async fn extract_file(
        &self,
        img: &PulledImage,
        path_in_image: &str,
        dest: &Path,
    ) -> Result<()> {
        let target = crate::layers::normalize_path(path_in_image);
        let (manifest, _) = self.resolve_image_target(img).await?;
        let blobs = manifest.layers;
        let file_name = dest
            .file_name()
            .with_context(|| format!("{} has no file name", dest.display()))?;
        let tmp = dest.with_file_name(format!(".{}.dicer-tmp", file_name.to_string_lossy()));
        let dest = dest.to_owned();
        let ctx = self.ctx.clone();
        let handle = tokio::runtime::Handle::current();
        let reference = img.reference.clone();

        tokio::task::spawn_blocking(move || -> Result<()> {
            let mut file =
                fs::File::create(&tmp).with_context(|| format!("creating {}", tmp.display()))?;
            let n = blobs.len();
            let found = layers::find_in_layers(
                n,
                // Index 0 is the newest layer, the last in the manifest.
                |i| open_blob(&handle, &ctx, &blobs[n - 1 - i]),
                &target,
                &mut file,
            )
            .and_then(|mode| {
                file.flush()?;
                file.sync_all()?;
                drop(file);
                set_mode(&tmp, mode)?;
                fs::rename(&tmp, &dest)
                    .with_context(|| format!("renaming {} to {}", tmp.display(), dest.display()))
            });
            if found.is_err() {
                let _ = fs::remove_file(&tmp);
            }
            found.with_context(|| format!("extracting /{target} from {reference}"))
        })
        .await
        .context("extract task panicked")?
    }

    // ---- internals -------------------------------------------------------

    async fn prepare(&self, key: &str, parent: &str, size: u64) -> Result<RootDisk> {
        validate_name("root disk key", key)?;
        let lease = disk_lease_id(key);
        let snapshot = disk_snapshot_key(key);
        let created_lease = self.ensure_lease(&lease).await?;
        let mut client = SnapshotsClient::new(self.ctx.channel.clone());
        let res = client
            .prepare(self.ctx.request(
                PrepareSnapshotRequest {
                    snapshotter: self.cfg.snapshotter.clone(),
                    key: snapshot.clone(),
                    parent: parent.to_owned(),
                    labels: HashMap::from([(LABEL_KEY.to_owned(), key.to_owned())]),
                },
                Some(&lease),
            )?)
            .await;
        let fresh = res.is_ok();
        let mounts = match res {
            Ok(r) => r.into_inner().mounts,
            Err(s) if s.code() == Code::AlreadyExists => {
                let info = client
                    .stat(self.ctx.request(
                        StatSnapshotRequest {
                            snapshotter: self.cfg.snapshotter.clone(),
                            key: snapshot.clone(),
                        },
                        None,
                    )?)
                    .await
                    .with_context(|| format!("looking up root disk {key}"))?
                    .into_inner()
                    .info;
                if let Some(info) = info
                    && info.parent != parent
                {
                    bail!(
                        "root disk {key} already exists on {} instead of {parent}",
                        info.parent
                    );
                }
                client
                    .mounts(self.ctx.request(
                        MountsRequest {
                            snapshotter: self.cfg.snapshotter.clone(),
                            key: snapshot.clone(),
                        },
                        None,
                    )?)
                    .await
                    .with_context(|| format!("getting mounts of root disk {key}"))?
                    .into_inner()
                    .mounts
            }
            Err(s) => {
                if created_lease {
                    let _ = self.delete_lease(&lease).await;
                }
                return Err(s).with_context(|| format!("preparing root disk {key} on {parent}"));
            }
        };
        let mounts: Vec<MountInfo> = mounts
            .into_iter()
            .map(|m| MountInfo {
                kind: m.r#type,
                source: m.source,
                options: m.options,
            })
            .collect();
        let device = mounts_to_device(&self.cfg.snapshotter, &mounts)?;
        let snapshotter = self.cfg.snapshotter.clone();
        let dev = device.clone();
        let sized = tokio::task::spawn_blocking(move || {
            crate::resize::ensure_size(&snapshotter, &dev, size, fresh)
        })
        .await
        .context("resize task panicked")
        .and_then(|r| r)
        .with_context(|| format!("sizing root disk {key}"));
        if let Err(e) = sized {
            if fresh && let Err(re) = self.remove_root_disk(key).await {
                tracing::warn!("remove root disk {key}: {re:#}");
            }
            return Err(e);
        }
        Ok(RootDisk {
            key: key.to_owned(),
            device,
        })
    }

    async fn snapshot_exists(&self, key: &str) -> Result<bool> {
        let res = SnapshotsClient::new(self.ctx.channel.clone())
            .stat(self.ctx.request(
                StatSnapshotRequest {
                    snapshotter: self.cfg.snapshotter.clone(),
                    key: key.to_owned(),
                },
                None,
            )?)
            .await;
        if is_code(&res, Code::NotFound) {
            return Ok(false);
        }
        res.with_context(|| format!("looking up snapshot {key}"))?;
        Ok(true)
    }

    async fn remove_snapshot(&self, key: &str) -> Result<()> {
        let res = SnapshotsClient::new(self.ctx.channel.clone())
            .remove(self.ctx.request(
                RemoveSnapshotRequest {
                    snapshotter: self.cfg.snapshotter.clone(),
                    key: key.to_owned(),
                },
                None,
            )?)
            .await;
        if is_code(&res, Code::NotFound) {
            return Ok(());
        }
        if let Err(s) = &res
            && s.code() == Code::FailedPrecondition
        {
            bail!(
                "snapshot {key} is still in use by other snapshots: {}",
                s.message()
            );
        }
        res.with_context(|| format!("removing snapshot {key}"))?;
        Ok(())
    }

    /// Creates the lease `id` unless it exists. Returns whether it created it.
    async fn ensure_lease(&self, id: &str) -> Result<bool> {
        let res = LeasesClient::new(self.ctx.channel.clone())
            .create(self.ctx.request(
                CreateRequest {
                    id: id.to_owned(),
                    labels: HashMap::new(),
                },
                None,
            )?)
            .await;
        if is_code(&res, Code::AlreadyExists) {
            return Ok(false);
        }
        res.with_context(|| format!("creating lease {id}"))?;
        Ok(true)
    }

    async fn delete_lease(&self, id: &str) -> Result<()> {
        let res = LeasesClient::new(self.ctx.channel.clone())
            .delete(self.ctx.request(
                DeleteRequest {
                    id: id.to_owned(),
                    sync: true,
                },
                None,
            )?)
            .await;
        if is_code(&res, Code::NotFound) {
            return Ok(());
        }
        res.with_context(|| format!("deleting lease {id}"))?;
        Ok(())
    }

    /// Reads the image's manifest and config for its architecture.
    async fn resolve_image_target(
        &self,
        img: &PulledImage,
    ) -> Result<(ManifestInfo, manifest::ConfigInfo)> {
        self.resolve_manifest("", &img.digest, &img.arch).await
    }

    async fn resolve_manifest(
        &self,
        media_type: &str,
        digest: &str,
        arch: &str,
    ) -> Result<(ManifestInfo, manifest::ConfigInfo)> {
        let target = self.read_blob(digest).await?;
        let manifest_json = if manifest::is_index(media_type, &target)? {
            let manifest_digest = manifest::select_manifest(&target, arch)?;
            self.read_blob(&manifest_digest).await?
        } else {
            target
        };
        let manifest = manifest::parse_manifest(&manifest_json)?;
        let config = manifest::parse_config(&self.read_blob(&manifest.config_digest).await?)?;
        if manifest.layers.len() != config.diff_ids.len() {
            bail!(
                "manifest has {} layers but its config has {} diff IDs",
                manifest.layers.len(),
                config.diff_ids.len()
            );
        }
        Ok((manifest, config))
    }

    /// Reads a small blob (index, manifest, config) from the content store.
    async fn read_blob(&self, digest: &str) -> Result<Vec<u8>> {
        let mut stream = ContentClient::new(self.ctx.channel.clone())
            .read(self.ctx.request(
                ReadContentRequest {
                    digest: digest.to_owned(),
                    offset: 0,
                    size: 0,
                },
                None,
            )?)
            .await
            .with_context(|| format!("reading blob {digest}"))?
            .into_inner();
        let mut data = Vec::new();
        while let Some(chunk) = stream
            .message()
            .await
            .with_context(|| format!("reading blob {digest}"))?
        {
            data.extend_from_slice(&chunk.data);
            if data.len() as i64 > MAX_JSON_BLOB {
                bail!("blob {digest} is larger than {MAX_JSON_BLOB} bytes");
            }
        }
        Ok(data)
    }
}

/// Streams a blob from the content store into a blocking reader. Must be
/// called off the async runtime (from `spawn_blocking`).
fn open_blob(handle: &tokio::runtime::Handle, ctx: &Ctx, digest: &str) -> Result<BlobReader> {
    let req = ctx.request(
        ReadContentRequest {
            digest: digest.to_owned(),
            offset: 0,
            size: 0,
        },
        None,
    )?;
    let (tx, rx) = tokio::sync::mpsc::channel(16);
    let channel = ctx.channel.clone();
    let digest = digest.to_owned();
    handle.spawn(async move {
        let to_io = |s: Status| io::Error::other(format!("reading blob {digest}: {s}"));
        let mut stream = match ContentClient::new(channel).read(req).await {
            Ok(r) => r.into_inner(),
            Err(s) => {
                let _ = tx.send(Err(to_io(s))).await;
                return;
            }
        };
        loop {
            match stream.message().await {
                Ok(Some(chunk)) => {
                    // The reader stops early once it has found the file.
                    if tx.send(Ok(chunk.data)).await.is_err() {
                        return;
                    }
                }
                Ok(None) => return,
                Err(s) => {
                    let _ = tx.send(Err(to_io(s))).await;
                    return;
                }
            }
        }
    });
    Ok(BlobReader {
        rx,
        buf: Vec::new(),
        pos: 0,
    })
}

struct BlobReader {
    rx: tokio::sync::mpsc::Receiver<io::Result<Vec<u8>>>,
    buf: Vec<u8>,
    pos: usize,
}

impl Read for BlobReader {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        while self.pos >= self.buf.len() {
            match self.rx.blocking_recv() {
                Some(Ok(chunk)) => {
                    self.buf = chunk;
                    self.pos = 0;
                }
                Some(Err(e)) => return Err(e),
                None => return Ok(0),
            }
        }
        let n = out.len().min(self.buf.len() - self.pos);
        out[..n].copy_from_slice(&self.buf[self.pos..self.pos + n]);
        self.pos += n;
        Ok(n)
    }
}

fn set_mode(path: &Path, mode: u32) -> Result<()> {
    use std::os::unix::fs::PermissionsExt;
    // Keep the permission bits (but not setuid/setgid/sticky), and keep the
    // file readable and writable by its owner.
    fs::set_permissions(path, fs::Permissions::from_mode((mode & 0o777) | 0o600))
        .with_context(|| format!("setting permissions of {}", path.display()))
}
