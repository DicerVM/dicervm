//! The `firecracker` runtime: containerd devmapper root disks, TAP networking
//! and Firecracker VMMs.

use super::{AgentIo, BootProvider, DiskSource, Instance, LaunchSpec, LiveCommitError, Runtime};
use crate::config::{Config, HostGroupConfig, Paths};
use anyhow::Context;
use async_trait::async_trait;
use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use dicer_image::{ImageConfig, ImageService, PulledImage};
use dicer_net::{HostNetwork, Mode, NetworkSpec, VmIface};
use dicer_types::boot::{BOOT_PORT, UserdataResult};
use dicer_vmm::{FirecrackerConfig, Machine, VmSpec};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Arc,
};
use tokio::sync::Mutex;

pub struct FirecrackerRuntime {
    fc: FirecrackerConfig,
    images: ImageService,
    net: HostNetwork,
    cfg: Config,
    paths: Paths,
    pulled: Mutex<HashMap<String, PulledImage>>,
    kernels: Mutex<HashMap<String, PathBuf>>,
    ifaces: Mutex<HashMap<String, VmIface>>,
}

impl FirecrackerRuntime {
    pub async fn new(
        cfg: Config,
        paths: Paths,
        firecracker: PathBuf,
        containerd: PathBuf,
    ) -> anyhow::Result<Self> {
        let images = ImageService::connect(ImageConfig {
            socket: containerd,
            insecure_registries: cfg.insecure_registry.hosts(),
            hosts_dir: paths.state_dir.join("registry-hosts"),
            ..Default::default()
        })
        .await
        .context("connect to containerd")?;
        let net = HostNetwork::new().await.context("open netlink")?;
        Ok(Self {
            fc: FirecrackerConfig {
                binary: firecracker,
            },
            images,
            net,
            cfg,
            paths,
            pulled: Mutex::default(),
            kernels: Mutex::default(),
            ifaces: Mutex::default(),
        })
    }

    async fn image(&self, reference: &str) -> anyhow::Result<PulledImage> {
        if let Some(p) = self.pulled.lock().await.get(reference) {
            return Ok(p.clone());
        }
        tracing::info!("pulling {reference}");
        let p = self
            .images
            .pull(reference)
            .await
            .with_context(|| format!("pull {reference}"))?;
        self.pulled
            .lock()
            .await
            .insert(reference.to_string(), p.clone());
        Ok(p)
    }

    /// The kernel: `kernel_file`, else `/boot/vmlinux` from `kernel_image` (or the rootfs image).
    async fn kernel(&self, rootfs_image: &str) -> anyhow::Result<PathBuf> {
        if !self.cfg.kernel_file.is_empty() {
            return Ok(PathBuf::from(&self.cfg.kernel_file));
        }
        let reference = if self.cfg.kernel_image.is_empty() {
            rootfs_image
        } else {
            &self.cfg.kernel_image
        };
        let mut kernels = self.kernels.lock().await;
        if let Some(k) = kernels.get(reference) {
            return Ok(k.clone());
        }
        let img = self.image(reference).await?;
        let dest = self
            .paths
            .run_dir
            .join("kernels")
            .join(format!("{}.vmlinux", img.digest.replace(':', "-")));
        if !dest.exists() {
            std::fs::create_dir_all(dest.parent().unwrap())?;
            self.images
                .extract_file(&img, "/boot/vmlinux", &dest)
                .await
                .with_context(|| format!("extract /boot/vmlinux from {reference}"))?;
        }
        kernels.insert(reference.to_string(), dest.clone());
        Ok(dest)
    }
}

/// `sbox-12` → 12.
pub fn host_index(hostname: &str) -> u32 {
    hostname
        .rsplit('-')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(0)
}

struct FcInstance {
    machine: Machine,
    boot_server: tokio::task::JoinHandle<()>,
}

impl Drop for FcInstance {
    fn drop(&mut self) {
        self.boot_server.abort();
    }
}

#[async_trait]
impl Instance for FcInstance {
    async fn connect_agent(&self) -> anyhow::Result<AgentIo> {
        let s = dicer_vmm::vsock::connect(
            &self.machine.spec.vsock_socket(),
            dicer_types::boot::AGENT_PORT,
        )
        .await?;
        Ok(Box::new(s))
    }
    async fn pause(&self) -> anyhow::Result<()> {
        self.machine.pause().await
    }
    async fn resume(&self) -> anyhow::Result<()> {
        self.machine.resume().await
    }
    async fn snapshot(&self, snapshot: &Path, memory: &Path) -> anyhow::Result<()> {
        self.machine.snapshot(snapshot, memory).await
    }
    fn root_disk(&self) -> anyhow::Result<PathBuf> {
        self.machine.root_disk()
    }
    async fn swap_root_disk(&self, device: &Path) -> anyhow::Result<()> {
        self.machine.swap_root_disk(device).await
    }
    async fn request_stop(&self) -> anyhow::Result<()> {
        // A guest reboot makes Firecracker exit (reboot=k). Ask systemd via the
        // agent first; fall back to Ctrl-Alt-Del (x86_64 only).
        let req = axum::http::Request::post(
            "/v1/exec?cmd=systemctl&args=reboot&args=--no-block&buffered=true&uid=0",
        )
        .header(axum::http::header::HOST, "agent")
        .body(axum::body::Body::empty())?;
        let via_agent = tokio::time::timeout(
            std::time::Duration::from_secs(5),
            crate::agent::send(self, req),
        )
        .await;
        if matches!(via_agent, Ok(Ok(ref r)) if r.status().is_success()) {
            return Ok(());
        }
        if cfg!(target_arch = "x86_64") {
            self.machine.ctrl_alt_del().await
        } else {
            anyhow::bail!("the guest agent did not accept the reboot request")
        }
    }
    async fn wait_exit(&self) {
        self.machine.wait().await;
    }
    async fn kill(&self) {
        self.machine.kill().await;
    }
}

#[derive(Clone)]
struct BootState {
    hostname: String,
    provider: Arc<dyn BootProvider>,
}

/// Serve the boot protocol on `<vsock>_1025` for one VM.
fn serve_boot(
    vsock: &Path,
    hostname: &str,
    provider: Arc<dyn BootProvider>,
) -> anyhow::Result<tokio::task::JoinHandle<()>> {
    let path = dicer_vmm::vsock::listen_path(vsock, BOOT_PORT);
    let _ = std::fs::remove_file(&path);
    let listener = tokio::net::UnixListener::bind(&path)
        .with_context(|| format!("bind {}", path.display()))?;
    let state = BootState {
        hostname: hostname.to_string(),
        provider,
    };
    let app =
        Router::new()
            .route(
                "/v1/boot",
                get(|State(s): State<BootState>| async move {
                    match s.provider.boot_config(&s.hostname).await {
                        Some(b) => Ok(Json(b)),
                        None => Err(axum::http::StatusCode::NOT_FOUND),
                    }
                }),
            )
            .route(
                "/v1/secrets",
                get(|State(s): State<BootState>| async move {
                    Json(s.provider.secrets(&s.hostname).await)
                }),
            )
            .route(
                "/v1/userdata",
                post(
                    |State(s): State<BootState>, Json(r): Json<UserdataResult>| async move {
                        s.provider.userdata_done(&s.hostname, r.exit_code).await;
                        Json(serde_json::json!({}))
                    },
                ),
            )
            .with_state(state);
    Ok(tokio::spawn(async move {
        let _ = axum::serve(listener, app).await;
    }))
}

#[async_trait]
impl Runtime for FirecrackerRuntime {
    fn name(&self) -> &'static str {
        "firecracker"
    }

    fn supports_snapshots(&self) -> bool {
        true
    }

    async fn init_group(
        &self,
        group: &HostGroupConfig,
        net: &NetworkSpec,
        image: &str,
    ) -> anyhow::Result<()> {
        self.net
            .ensure_group(net)
            .await
            .with_context(|| format!("network for group {}", group.name))?;
        if !image.is_empty() {
            self.image(image).await?;
            self.kernel(image).await?;
        }
        Ok(())
    }

    async fn launch(&self, spec: LaunchSpec) -> anyhow::Result<Arc<dyn Instance>> {
        let image = self.cfg.image_for(&spec.group);
        let size = spec.group.storage_size_bytes()?;
        let disk = match &spec.disk {
            DiskSource::Image(reference) => {
                let img = self.image(reference).await?;
                match self
                    .images
                    .prepare_root_disk(&img, &spec.hostname, size)
                    .await
                {
                    Ok(d) => d,
                    Err(e) if e.chain().any(|c| c.is::<dicer_image::TooSmall>()) => {
                        return Err(e);
                    }
                    Err(e) => {
                        // `dicer image remove` may have removed the cached
                        // image: pull it again and retry once.
                        tracing::warn!("prepare root disk: {e:#}; pulling {reference} again");
                        self.pulled.lock().await.remove(reference);
                        let img = self.image(reference).await?;
                        self.images
                            .prepare_root_disk(&img, &spec.hostname, size)
                            .await?
                    }
                }
            }
            DiskSource::Commit(id) => {
                self.images
                    .prepare_from_commit(id, &spec.hostname, size)
                    .await?
            }
        };
        let kernel = self.kernel(&image).await?;

        let (tap, ip_arg, netns) = match &spec.network {
            Some((net, lease)) => {
                let tap = dicer_net::tap_name(&net.tap_prefix, host_index(&spec.hostname));
                let iface = self
                    .net
                    .create_vm_iface(net, &tap, &spec.hostname, lease)
                    .await?;
                if spec.quarantine {
                    self.net.set_vm_iface_up(&iface, false).await?;
                }
                let mac = iface.mac;
                let netns = iface.netns_path();
                self.ifaces
                    .lock()
                    .await
                    .insert(spec.hostname.clone(), iface);
                let ip = dicer_net::kernel_ip_arg_with_dns(
                    lease,
                    &spec.hostname,
                    "eth0",
                    &net.effective_dns(),
                );
                (Some((tap, mac)), Some(ip), netns)
            }
            None => (None, None, None),
        };

        let vm_spec = VmSpec {
            id: spec.hostname.clone(),
            vcpus: spec.vcpus,
            mem_mib: spec.ram_bytes >> 20,
            kernel,
            boot_args: dicer_vmm::boot_args(ip_arg.as_deref(), &[]),
            root_disk: disk.device,
            tap,
            run_dir: self.paths.vm_run_dir(&spec.hostname),
            console_log: self.paths.console_log(&spec.hostname),
            track_dirty_pages: false,
            netns,
        };
        std::fs::create_dir_all(&vm_spec.run_dir)?;
        let boot_server = serve_boot(&vm_spec.vsock_socket(), &spec.hostname, spec.boot.clone())?;
        let machine = match &spec.restore {
            Some(snap) => Machine::restore(&self.fc, vm_spec, &snap.snapshot, &snap.memory).await,
            None => Machine::launch(&self.fc, vm_spec).await,
        };
        match machine {
            Ok(machine) => Ok(Arc::new(FcInstance {
                machine,
                boot_server,
            })),
            Err(e) => {
                boot_server.abort();
                Err(e)
            }
        }
    }

    async fn release_network(
        &self,
        hostname: &str,
        net: Option<&NetworkSpec>,
    ) -> anyhow::Result<()> {
        dicer_vmm::kill_stale(&self.paths.vm_run_dir(hostname)).await;
        let iface = match self.ifaces.lock().await.remove(hostname) {
            Some(i) => Some(i),
            None => net.map(|n| {
                let tap = dicer_net::tap_name(&n.tap_prefix, host_index(hostname));
                VmIface {
                    netns: (n.mode == Mode::Isolated).then(|| dicer_net::netns_name(&tap)),
                    mac: dicer_net::mac_for(&n.group, hostname),
                    tap,
                }
            }),
        };
        if let Some(iface) = iface {
            self.net.delete_vm_iface(&iface).await?;
        }
        let _ = std::fs::remove_dir_all(self.paths.vm_run_dir(hostname));
        Ok(())
    }

    async fn teardown_group(&self, net: &NetworkSpec) -> anyhow::Result<()> {
        self.net.teardown_group(net).await
    }

    async fn remove_disk(&self, hostname: &str) -> anyhow::Result<()> {
        // A VMM left over from a previous daemon would keep the device busy.
        dicer_vmm::kill_stale(&self.paths.vm_run_dir(hostname)).await;
        self.images.remove_root_disk(hostname).await
    }

    async fn commit_disk(&self, hostname: &str, commit_id: &str) -> anyhow::Result<()> {
        self.images.commit_root_disk(hostname, commit_id).await?;
        // Committing consumes the VM's active snapshot; give it a fresh one on
        // top of the commit so the source VM can still be relaunched. It is
        // sized to the commit's filesystem; launch applies storage_size.
        self.images
            .prepare_from_commit(commit_id, hostname, 0)
            .await?;
        Ok(())
    }

    async fn remove_commit(&self, commit_id: &str) -> anyhow::Result<()> {
        self.images.remove_commit(commit_id).await
    }

    /// The VM is paused, so nothing writes to its disk. Committing the active
    /// devmapper snapshot turns that thin device into the commit: containerd
    /// suspends/resumes it (flushing in-flight I/O) and deactivates it with a
    /// deferred remove, so the open Firecracker file descriptor keeps working
    /// but must not be written to again. A new active snapshot on top of the
    /// commit (same content, new thin device) is prepared under the VM's disk
    /// key and the paused VM's drive is re-pointed at it before it resumes.
    async fn commit_live_disk(
        &self,
        hostname: &str,
        commit_id: &str,
        inst: &dyn Instance,
    ) -> Result<(), LiveCommitError> {
        let before = |error: anyhow::Error| LiveCommitError {
            committed: false,
            error,
        };
        let after = |error: anyhow::Error| LiveCommitError {
            committed: true,
            error,
        };
        let device = inst.root_disk().map_err(before)?;
        // Firecracker writes through the host page cache of the device.
        flush_block_device(&device)
            .with_context(|| format!("flush {}", device.display()))
            .map_err(before)?;
        self.images
            .commit_root_disk(hostname, commit_id)
            .await
            .map_err(before)?;
        let disk = self
            .images
            .prepare_from_commit(commit_id, hostname, 0)
            .await
            .map_err(after)?;
        inst.swap_root_disk(&disk.device).await.map_err(after)?;
        Ok(())
    }

    async fn set_quarantine(&self, hostname: &str, quarantined: bool) -> anyhow::Result<()> {
        let iface = self.ifaces.lock().await.get(hostname).cloned();
        match iface {
            Some(i) => self.net.set_vm_iface_up(&i, !quarantined).await,
            None => Ok(()),
        }
    }
}

/// `fsync` a block device: writes its dirty page-cache pages to the device.
fn flush_block_device(dev: &Path) -> anyhow::Result<()> {
    let f = std::fs::OpenOptions::new().read(true).open(dev)?;
    f.sync_all()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    #[test]
    fn index() {
        assert_eq!(super::host_index("sbox-12"), 12);
        assert_eq!(super::host_index("my-group-3"), 3);
    }
}
