//! Firecracker process management.
//!
//! The Firecracker API is driven through the `firecracker` crate. Processes are
//! spawned here rather than with its process builder so that the serial console
//! (Firecracker's stdout) can be written to a per-VM log file.

pub mod vsock;

use anyhow::{Context, bail};
use firecracker::sdk::{
    Vm, VmBuilder,
    types::{
        BootSource, Drive, MachineConfiguration, NetworkInterface, SnapshotCreateParams,
        SnapshotLoadParams, Vsock,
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
    vm: Vm,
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

/// Spawns `cmd` in a new session and, when `netns` is set, inside that
/// network namespace.
///
/// The namespace matters for isolated networking: there the VM's TAP exists
/// only inside the namespace, while the host namespace has a veth with the
/// same name. A Firecracker started in the host namespace opens that name
/// with `TUNSETIFF`, which fails with EINVAL on a non-TUN device ("Invalid
/// TUN/TAP Backend provided by ...").
pub fn spawn_detached(mut cmd: Command, netns: Option<&Path>) -> anyhow::Result<Child> {
    use std::os::fd::AsRawFd;
    // Opened before forking: only async-signal-safe calls (no allocation)
    // may run between fork and exec. The descriptor is close-on-exec.
    let ns = netns
        .map(|p| std::fs::File::open(p).with_context(|| format!("open {}", p.display())))
        .transpose()?;
    let ns_fd = ns.as_ref().map(|f| f.as_raw_fd());
    // SAFETY: setsid and setns are plain syscalls, async-signal-safe. `ns_fd`
    // stays open until `spawn` returns because `ns` outlives it. A new session
    // keeps terminal signals aimed at the daemon away from the VMM.
    unsafe {
        cmd.pre_exec(move || {
            nix::unistd::setsid().map_err(std::io::Error::from)?;
            if let Some(fd) = ns_fd {
                let fd = std::os::fd::BorrowedFd::borrow_raw(fd);
                nix::sched::setns(fd, nix::sched::CloneFlags::CLONE_NEWNET)
                    .map_err(std::io::Error::from)?;
            }
            Ok(())
        });
    }
    let child = cmd.spawn()?;
    drop(ns);
    Ok(child)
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
    let mut cmd = Command::new(&cfg.binary);
    cmd.arg("--api-sock")
        .arg(spec.api_socket())
        .arg("--id")
        .arg(&spec.id)
        .stdin(Stdio::null())
        .stdout(log.try_clone()?)
        .stderr(log)
        .kill_on_drop(false);
    let mut child = spawn_detached(cmd, spec.netns.as_deref())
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
                path_on_host: Some(spec.root_disk.display().to_string()),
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
                    vm,
                    spec,
                })
            }
            Err(e) => {
                let _ = child.kill().await;
                Err(anyhow::anyhow!("configure firecracker: {e}"))
            }
        }
    }

    /// Spawn Firecracker and restore a snapshot taken with [`Machine::snapshot`].
    pub async fn restore(
        cfg: &FirecrackerConfig,
        spec: VmSpec,
        snapshot: &Path,
        memory: &Path,
    ) -> anyhow::Result<Self> {
        let mut child = spawn_process(cfg, &spec).await?;
        let params = SnapshotLoadParams {
            snapshot_path: snapshot.display().to_string(),
            mem_file_path: Some(memory.display().to_string()),
            mem_backend: None,
            enable_diff_snapshots: None,
            track_dirty_pages: Some(spec.track_dirty_pages),
            resume_vm: Some(true),
            network_overrides: vec![],
        };
        match firecracker::sdk::restore(spec.api_socket(), params).await {
            Ok(vm) => {
                let (pid, exited) = watch_exit(child);
                Ok(Self {
                    pid,
                    exited,
                    vm,
                    spec,
                })
            }
            Err(e) => {
                let _ = child.kill().await;
                Err(anyhow::anyhow!("restore snapshot: {e}"))
            }
        }
    }

    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    pub async fn pause(&self) -> anyhow::Result<()> {
        self.vm
            .pause()
            .await
            .map_err(|e| anyhow::anyhow!("pause: {e}"))
    }

    pub async fn resume(&self) -> anyhow::Result<()> {
        self.vm
            .resume()
            .await
            .map_err(|e| anyhow::anyhow!("resume: {e}"))
    }

    /// Take a full snapshot. The VM must be paused.
    pub async fn snapshot(&self, snapshot: &Path, memory: &Path) -> anyhow::Result<()> {
        self.vm
            .client()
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
        self.vm
            .send_ctrl_alt_del()
            .await
            .map_err(|e| anyhow::anyhow!("send ctrl-alt-del: {e}"))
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_format() {
        assert_eq!(
            format_mac(&[0x02, 0xfc, 0, 1, 0xab, 0xff]),
            "02:fc:00:01:ab:ff"
        );
    }

    /// `net:[<inode>]` of the network namespace `cmd` runs in.
    async fn child_netns(netns: Option<&Path>) -> String {
        let mut cmd = Command::new("readlink");
        cmd.arg("/proc/self/ns/net").stdout(Stdio::piped());
        let out = spawn_detached(cmd, netns)
            .unwrap()
            .wait_with_output()
            .await
            .unwrap();
        assert!(out.status.success());
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// Isolated-mode VMs only work when the VMM really runs inside the VM's
    /// namespace (where its TAP is).
    ///
    /// `unshare -rn cargo test -p dicer-vmm -- --ignored`, or as root.
    #[tokio::test]
    #[ignore = "needs CAP_SYS_ADMIN, e.g. under `unshare -rn`"]
    async fn spawns_inside_the_given_netns() {
        use std::os::fd::AsRawFd;
        use std::os::unix::fs::MetadataExt;
        // A throwaway namespace, kept alive by the descriptor alone.
        let ns = std::thread::spawn(|| {
            nix::sched::unshare(nix::sched::CloneFlags::CLONE_NEWNET).unwrap();
            std::fs::File::open("/proc/thread-self/ns/net").unwrap()
        })
        .join()
        .unwrap();
        let want = format!("net:[{}]", ns.metadata().unwrap().ino());
        let path = PathBuf::from(format!("/proc/self/fd/{}", ns.as_raw_fd()));
        assert_eq!(child_netns(Some(&path)).await, want);
        assert_ne!(child_netns(None).await, want);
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
