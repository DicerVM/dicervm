//! Firecracker process management.
//!
//! The Firecracker API is driven through the `firecracker` crate. Processes are
//! spawned here rather than with its process builder so that the serial console
//! (Firecracker's stdout) can be written to a per-VM log file.

pub mod vsock;

use anyhow::{Context, bail};
use firecracker::{
    api::ClientInfo,
    sdk::{
        Client, VmBuilder,
        types::{
            BootSource, Drive, InstanceActionInfoActionType, MachineConfiguration,
            NetworkInterface, PartialDrive, SnapshotCreateParams, VmState, Vsock,
        },
    },
};
use std::{
    num::NonZeroU64,
    path::{Path, PathBuf},
    process::Stdio,
    time::Duration,
};
use tokio::{
    process::{Child, Command},
    sync::watch,
};

/// Guest CID used for every VM (each VM has its own vsock device, so CIDs don't clash).
pub const GUEST_CID: u32 = 3;

/// Kernel arguments for a microVM booting systemd from `/dev/vda`.
pub const BASE_BOOT_ARGS: &str =
    "console=ttyS0 reboot=k panic=1 pci=off root=/dev/vda rw init=/sbin/init";

#[derive(Debug, Clone)]
pub struct FirecrackerConfig {
    /// Path to the `firecracker` binary.
    pub binary: PathBuf,
}

/// Everything needed to boot one VM.
#[derive(Debug, Clone)]
pub struct VmSpec {
    pub id: String,
    pub vcpus: u32,
    pub mem_mib: u64,
    pub kernel: PathBuf,
    pub boot_args: String,
    pub root_disk: PathBuf,
    /// TAP device name and guest MAC; `None` for VMs without networking.
    pub tap: Option<(String, [u8; 6])>,
    /// Directory for the API socket, vsock socket and snapshot files.
    pub run_dir: PathBuf,
    /// Serial console log (appended).
    pub console_log: PathBuf,
    /// Track dirty pages so memory snapshots can be taken later.
    pub track_dirty_pages: bool,
    /// Run the VMM inside this network namespace (e.g. `/run/netns/dicer-vm1`).
    pub netns: Option<PathBuf>,
}

impl VmSpec {
    pub fn api_socket(&self) -> PathBuf {
        self.run_dir.join("firecracker.sock")
    }
    pub fn vsock_socket(&self) -> PathBuf {
        self.run_dir.join("vsock.sock")
    }
    pub fn pid_file(&self) -> PathBuf {
        self.run_dir.join("firecracker.pid")
    }
    /// Symlink to the root disk. Firecracker runs with `run_dir` as its working
    /// directory and is given the drive as the relative path [`ROOT_DISK_LINK`],
    /// so a memory snapshot does not name a host device: a VM restored from it
    /// in another run directory opens its own disk.
    pub fn root_disk_link(&self) -> PathBuf {
        self.run_dir.join(ROOT_DISK_LINK)
    }
}

/// Drive path handed to Firecracker, relative to the VM's run directory.
pub const ROOT_DISK_LINK: &str = "rootfs";

/// Point `link` at `target`, replacing it atomically.
fn replace_symlink(target: &Path, link: &Path) -> std::io::Result<()> {
    let tmp = link.with_extension("tmp-link");
    let _ = std::fs::remove_file(&tmp);
    std::os::unix::fs::symlink(target, &tmp)?;
    std::fs::rename(&tmp, link)
}

/// Kill a Firecracker process left behind in `run_dir` (e.g. by a daemon that
/// died), identified by its pid file and checked against its command line.
pub async fn kill_stale(run_dir: &Path) {
    let pid_file = run_dir.join("firecracker.pid");
    let Some(pid) = std::fs::read_to_string(&pid_file)
        .ok()
        .and_then(|s| s.trim().parse::<i32>().ok())
    else {
        return;
    };
    let sock = run_dir.join("firecracker.sock");
    let ours = std::fs::read(format!("/proc/{pid}/cmdline"))
        .map(|c| {
            let c = String::from_utf8_lossy(&c);
            c.contains("firecracker") && c.contains(&*sock.to_string_lossy())
        })
        .unwrap_or(false);
    if ours {
        tracing::warn!(
            "killing stale firecracker (pid {pid}) in {}",
            run_dir.display()
        );
        let target = nix::unistd::Pid::from_raw(pid);
        let _ = nix::sys::signal::kill(target, nix::sys::signal::Signal::SIGKILL);
        for _ in 0..100 {
            if !Path::new(&format!("/proc/{pid}")).exists() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }
    let _ = std::fs::remove_file(pid_file);
}

/// Format a MAC address as `aa:bb:cc:dd:ee:ff`.
pub fn format_mac(mac: &[u8; 6]) -> String {
    mac.iter()
        .map(|b| format!("{b:02x}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Build the full kernel command line.
pub fn boot_args(ip_arg: Option<&str>, extra: &[&str]) -> String {
    let mut parts = vec![BASE_BOOT_ARGS.to_string()];
    if let Some(ip) = ip_arg {
        parts.push(ip.to_string());
    }
    parts.extend(extra.iter().map(|s| s.to_string()));
    parts.join(" ")
}

/// A running Firecracker process with a configured VM.
pub struct Machine {
    pid: Option<u32>,
    exited: watch::Receiver<Option<std::process::ExitStatus>>,
    client: Client,
    pub spec: VmSpec,
}

/// Reap the child in the background and publish its exit status.
fn watch_exit(
    mut child: Child,
) -> (
    Option<u32>,
    watch::Receiver<Option<std::process::ExitStatus>>,
) {
    let pid = child.id();
    let (tx, rx) = watch::channel(None);
    tokio::spawn(async move {
        let status = child.wait().await.ok();
        tx.send_replace(status.or(Some(std::os::unix::process::ExitStatusExt::from_raw(0))));
    });
    (pid, rx)
}

fn kill_pid(pid: Option<u32>) {
    if let Some(pid) = pid {
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGKILL,
        );
    }
}

async fn spawn_process(cfg: &FirecrackerConfig, spec: &VmSpec) -> anyhow::Result<Child> {
    std::fs::create_dir_all(&spec.run_dir)
        .with_context(|| format!("create {}", spec.run_dir.display()))?;
    kill_stale(&spec.run_dir).await;
    if let Some(parent) = spec.console_log.parent() {
        std::fs::create_dir_all(parent)?;
    }
    for s in [spec.api_socket(), spec.vsock_socket()] {
        let _ = std::fs::remove_file(s);
    }
    let log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&spec.console_log)?;
    replace_symlink(&spec.root_disk, &spec.root_disk_link())
        .with_context(|| format!("link {}", spec.root_disk_link().display()))?;
    // Opened before fork: only setns(2) runs in the child.
    let netns = match &spec.netns {
        Some(p) => Some(std::fs::File::open(p).with_context(|| format!("open {}", p.display()))?),
        None => None,
    };
    let mut cmd = Command::new(&cfg.binary);
    cmd.current_dir(&spec.run_dir)
        .arg("--api-sock")
        .arg(spec.api_socket())
        .arg("--id")
        .arg(&spec.id)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .kill_on_drop(false);
    // SAFETY: setsid is async-signal-safe. A new session keeps terminal signals
    // aimed at the daemon away from the VMM.
    unsafe {
        cmd.pre_exec(move || {
            if let Some(ns) = &netns {
                nix::sched::setns(ns, nix::sched::CloneFlags::CLONE_NEWNET)?;
            }
            nix::unistd::setsid()
                .map(|_| ())
                .map_err(std::io::Error::from)
        });
    }
    let mut child = cmd
        .spawn()
        .with_context(|| format!("spawn {}", cfg.binary.display()))?;
    if let Some(pid) = child.id() {
        let _ = std::fs::write(spec.pid_file(), pid.to_string());
    }

    // Wait for the API socket.
    let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
    while !spec.api_socket().exists() {
        if let Some(status) = child.try_wait()? {
            bail!(
                "firecracker exited during startup ({status}); see {}",
                spec.console_log.display()
            );
        }
        if tokio::time::Instant::now() > deadline {
            let _ = child.start_kill();
            bail!("timed out waiting for {}", spec.api_socket().display());
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    Ok(child)
}

impl Machine {
    /// Spawn Firecracker, configure the VM and boot it.
    pub async fn launch(cfg: &FirecrackerConfig, spec: VmSpec) -> anyhow::Result<Self> {
        let mut child = spawn_process(cfg, &spec).await?;
        let vcpus = NonZeroU64::new(spec.vcpus.max(1) as u64).unwrap();
        let mut b = VmBuilder::new(spec.api_socket())
            .boot_source(BootSource {
                kernel_image_path: spec.kernel.display().to_string(),
                boot_args: Some(spec.boot_args.clone()),
                initrd_path: None,
            })
            .machine_config(MachineConfiguration {
                vcpu_count: vcpus,
                mem_size_mib: spec.mem_mib as i64,
                smt: false,
                track_dirty_pages: spec.track_dirty_pages,
                cpu_template: None,
                huge_pages: None,
            })
            .root_drive(Drive {
                drive_id: "rootfs".into(),
                partuuid: None,
                is_root_device: true,
                cache_type: Default::default(),
                is_read_only: Some(false),
                path_on_host: Some(ROOT_DISK_LINK.into()),
                rate_limiter: None,
                io_engine: Default::default(),
                socket: None,
            })
            .vsock(Vsock {
                guest_cid: GUEST_CID as i64,
                uds_path: spec.vsock_socket().display().to_string(),
                vsock_id: None,
            });
        if let Some((tap, mac)) = &spec.tap {
            b = b.network_interface(NetworkInterface {
                iface_id: "eth0".into(),
                host_dev_name: tap.clone(),
                guest_mac: Some(format_mac(mac)),
                rx_rate_limiter: None,
                tx_rate_limiter: None,
            });
        }
        match b.start().await {
            Ok(vm) => {
                let (pid, exited) = watch_exit(child);
                Ok(Self {
                    pid,
                    exited,
                    client: vm.into_client(),
                    spec,
                })
            }
            Err(e) => {
                let _ = child.kill().await;
                Err(anyhow::anyhow!("configure firecracker: {e}"))
            }
        }
    }

    /// Spawn Firecracker, restore a snapshot taken with [`Machine::snapshot`]
    /// and resume it.
    ///
    /// The snapshot may come from another VM (a memory fork): the vsock socket
    /// and the TAP device are overridden with this spec's, and the drive is
    /// opened through this spec's run directory (see [`VmSpec::root_disk_link`]).
    pub async fn restore(
        cfg: &FirecrackerConfig,
        spec: VmSpec,
        snapshot: &Path,
        memory: &Path,
    ) -> anyhow::Result<Self> {
        let mut child = spawn_process(cfg, &spec).await?;
        let client = firecracker::sdk::connection::connect(spec.api_socket());
        let body = load_params(&spec, snapshot, memory);
        match put_raw(&client, "/snapshot/load", &body).await {
            Ok(()) => {
                let (pid, exited) = watch_exit(child);
                Ok(Self {
                    pid,
                    exited,
                    client,
                    spec,
                })
            }
            Err(e) => {
                let _ = child.kill().await;
                Err(e.context("restore snapshot"))
            }
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub async fn pause(&self) -> anyhow::Result<()> {
        self.client
            .patch_vm()
            .body_map(|b| b.state(VmState::Paused))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("pause: {e}"))?;
        Ok(())
    }

    pub async fn resume(&self) -> anyhow::Result<()> {
        self.client
            .patch_vm()
            .body_map(|b| b.state(VmState::Resumed))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("resume: {e}"))?;
        Ok(())
    }

    /// Switch the root drive's host backing to `device` (re-pointing the run
    /// directory's disk link). Used after the running VM's disk was committed.
    pub async fn swap_root_disk(&self, device: &Path) -> anyhow::Result<()> {
        let link = self.spec.root_disk_link();
        replace_symlink(device, &link).with_context(|| format!("link {}", link.display()))?;
        self.client
            .patch_guest_drive_by_id()
            .drive_id("rootfs")
            .body(PartialDrive {
                drive_id: "rootfs".into(),
                path_on_host: Some(ROOT_DISK_LINK.into()),
                rate_limiter: None,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("update root drive: {e}"))?;
        Ok(())
    }

    /// The root disk the VM currently uses (the target of its disk link).
    pub fn root_disk(&self) -> anyhow::Result<PathBuf> {
        let link = self.spec.root_disk_link();
        std::fs::read_link(&link).with_context(|| format!("read {}", link.display()))
    }

    /// Take a full snapshot. The VM must be paused.
    pub async fn snapshot(&self, snapshot: &Path, memory: &Path) -> anyhow::Result<()> {
        self.client
            .create_snapshot()
            .body(SnapshotCreateParams {
                snapshot_path: snapshot.display().to_string(),
                mem_file_path: memory.display().to_string(),
                snapshot_type: None,
            })
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("snapshot: {e}"))?;
        Ok(())
    }

    /// Ask the guest to reboot via Ctrl-Alt-Del (x86 only). With `reboot=k`
    /// a guest reboot makes Firecracker exit.
    pub async fn ctrl_alt_del(&self) -> anyhow::Result<()> {
        self.client
            .create_sync_action()
            .body_map(|b| b.action_type(InstanceActionInfoActionType::SendCtrlAltDel))
            .send()
            .await
            .map_err(|e| anyhow::anyhow!("send ctrl-alt-del: {e}"))?;
        Ok(())
    }

    /// Has the VMM exited?
    pub fn has_exited(&self) -> bool {
        self.exited.borrow().is_some()
    }

    /// Wait for the VMM to exit.
    pub async fn wait(&self) -> Option<std::process::ExitStatus> {
        let mut rx = self.exited.clone();
        rx.wait_for(|s| s.is_some()).await.ok().and_then(|s| *s)
    }

    /// Wait up to `timeout` for the VMM to exit, then kill it.
    pub async fn stop(&self, timeout: Duration) {
        if tokio::time::timeout(timeout, self.wait()).await.is_err() {
            kill_pid(self.pid);
            self.wait().await;
        }
        let _ = std::fs::remove_file(self.spec.api_socket());
        let _ = std::fs::remove_file(self.spec.vsock_socket());
        let _ = std::fs::remove_file(self.spec.pid_file());
    }

    pub async fn kill(&self) {
        self.stop(Duration::ZERO).await
    }
}

/// `PUT /snapshot/load` body. Built by hand: `vsock_override` (Firecracker
/// 1.14+) is missing from the `firecracker` crate's types.
fn load_params(spec: &VmSpec, snapshot: &Path, memory: &Path) -> serde_json::Value {
    let mut body = serde_json::json!({
        "snapshot_path": snapshot.display().to_string(),
        "mem_backend": {
            "backend_type": "File",
            "backend_path": memory.display().to_string(),
        },
        "track_dirty_pages": spec.track_dirty_pages,
        "resume_vm": true,
        "vsock_override": { "uds_path": spec.vsock_socket().display().to_string() },
    });
    if let Some((tap, _)) = &spec.tap {
        body["network_overrides"] = serde_json::json!([
            { "iface_id": "eth0", "host_dev_name": tap }
        ]);
    }
    body
}

/// A raw `PUT` to the Firecracker API.
async fn put_raw(client: &Client, path: &str, body: &serde_json::Value) -> anyhow::Result<()> {
    let resp = client
        .client()
        .put(format!("{}{path}", client.baseurl()))
        .header("content-type", "application/json")
        .body(body.to_string())
        .send()
        .await
        .with_context(|| format!("PUT {path}"))?;
    let status = resp.status();
    if !status.is_success() {
        let text = resp.text().await.unwrap_or_default();
        bail!("PUT {path}: {status}: {}", text.trim());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restore_overrides() {
        let spec = VmSpec {
            id: "child-2".into(),
            vcpus: 1,
            mem_mib: 512,
            kernel: "/k".into(),
            boot_args: String::new(),
            root_disk: "/dev/mapper/x".into(),
            tap: Some(("tap2".into(), [2, 0, 0, 0, 0, 2])),
            run_dir: "/run/d/vms/child-2".into(),
            console_log: "/log".into(),
            track_dirty_pages: false,
            netns: None,
        };
        let b = load_params(&spec, Path::new("/s/vm.snap"), Path::new("/s/vm.mem"));
        assert_eq!(b["mem_backend"]["backend_path"], "/s/vm.mem");
        assert_eq!(
            b["vsock_override"]["uds_path"],
            "/run/d/vms/child-2/vsock.sock"
        );
        assert_eq!(b["network_overrides"][0]["host_dev_name"], "tap2");
        assert_eq!(b["resume_vm"], true);
        let offline = VmSpec { tap: None, ..spec };
        let b = load_params(&offline, Path::new("/a"), Path::new("/b"));
        assert!(b.get("network_overrides").is_none());
    }

    #[test]
    fn symlink_replace() {
        let d = tempfile::tempdir().unwrap();
        let l = d.path().join("rootfs");
        replace_symlink(Path::new("/dev/a"), &l).unwrap();
        replace_symlink(Path::new("/dev/b"), &l).unwrap();
        assert_eq!(std::fs::read_link(&l).unwrap(), PathBuf::from("/dev/b"));
    }

    #[test]
    fn mac_format() {
        assert_eq!(
            format_mac(&[0x02, 0xfc, 0, 1, 0xab, 0xff]),
            "02:fc:00:01:ab:ff"
        );
    }

    #[test]
    fn args() {
        let a = boot_args(
            Some("ip=10.0.0.2::10.0.0.1:255.255.255.0:vm-1:eth0:off"),
            &["quiet"],
        );
        assert!(a.starts_with("console=ttyS0"));
        assert!(a.ends_with("eth0:off quiet"));
    }
}
