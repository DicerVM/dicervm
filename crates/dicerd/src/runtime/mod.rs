//! VM runtimes. `firecracker` runs real microVMs; `local` runs an in-process
//! guest agent per "VM" on the host, for development and API tests without
//! root or KVM.

pub mod firecracker;
pub mod local;

use crate::{config::HostGroupConfig, store::SuspendRecord};
use async_trait::async_trait;
use dicer_net::{Lease, NetworkSpec};
use dicer_types::boot::{BootConfig, SecretFile};
use std::{path::Path, sync::Arc};
use tokio::io::{AsyncRead, AsyncWrite};

pub trait AgentStream: AsyncRead + AsyncWrite + Unpin + Send {}
impl<T: AsyncRead + AsyncWrite + Unpin + Send> AgentStream for T {}
pub type AgentIo = Box<dyn AgentStream>;

/// What the daemon serves to a booting guest (see `dicer_types::boot`).
#[async_trait]
pub trait BootProvider: Send + Sync {
    async fn boot_config(&self, hostname: &str) -> Option<BootConfig>;
    async fn secrets(&self, hostname: &str) -> Vec<SecretFile>;
    async fn userdata_done(&self, hostname: &str, exit_code: i32);
}

/// Where a VM's root disk comes from.
#[derive(Debug, Clone)]
pub enum DiskSource {
    /// A fresh writable snapshot of `image` (reused if it already exists).
    Image(String),
    /// A writable snapshot of a committed disk.
    Commit(String),
}

pub struct LaunchSpec {
    pub hostname: String,
    pub group: HostGroupConfig,
    pub vcpus: u32,
    pub ram_bytes: u64,
    /// `None` = no NIC.
    pub network: Option<(NetworkSpec, Lease)>,
    pub disk: DiskSource,
    /// Resume from a memory snapshot instead of booting: the VM's own
    /// (suspend/restore) or a memory commit's (memory fork).
    pub restore: Option<SuspendRecord>,
    /// Start with the network interface down (a memory fork before
    /// finalisation); see [`Runtime::set_quarantine`].
    pub quarantine: bool,
    pub boot: Arc<dyn BootProvider>,
}

#[async_trait]
pub trait Instance: Send + Sync {
    /// A fresh byte stream to the guest agent's HTTP server.
    async fn connect_agent(&self) -> anyhow::Result<AgentIo>;
    async fn pause(&self) -> anyhow::Result<()>;
    async fn resume(&self) -> anyhow::Result<()>;
    /// Write a full memory snapshot. The VM must be paused.
    async fn snapshot(&self, snapshot: &Path, memory: &Path) -> anyhow::Result<()>;
    /// Host path of the root disk the VM is using.
    fn root_disk(&self) -> anyhow::Result<std::path::PathBuf> {
        anyhow::bail!("this runtime does not expose root disks")
    }
    /// Re-point the root drive at `device` (same content, new host backing).
    async fn swap_root_disk(&self, _device: &Path) -> anyhow::Result<()> {
        anyhow::bail!("this runtime cannot swap root disks")
    }
    /// Ask the guest to stop on its own (reboot ends a Firecracker VM).
    async fn request_stop(&self) -> anyhow::Result<()>;
    /// Resolves once the VM is gone.
    async fn wait_exit(&self);
    /// Kill the VMM immediately.
    async fn kill(&self);
}

#[async_trait]
pub trait Runtime: Send + Sync {
    fn name(&self) -> &'static str;
    fn supports_snapshots(&self) -> bool;
    /// Prepare host resources for a group (bridge, NAT, image pull).
    async fn init_group(
        &self,
        group: &HostGroupConfig,
        net: &NetworkSpec,
        image: &str,
    ) -> anyhow::Result<()>;
    async fn launch(&self, spec: LaunchSpec) -> anyhow::Result<Arc<dyn Instance>>;
    /// Remove a VM's network interface (VM stopped, disk kept).
    async fn release_network(
        &self,
        hostname: &str,
        net: Option<&NetworkSpec>,
    ) -> anyhow::Result<()>;
    /// Remove what `init_group` set up on the host (NAT chain, bridge). VM
    /// interfaces must be released first.
    async fn teardown_group(&self, _net: &NetworkSpec) -> anyhow::Result<()> {
        Ok(())
    }
    /// Remove a VM's disk.
    async fn remove_disk(&self, hostname: &str) -> anyhow::Result<()>;
    /// Commit a stopped VM's disk under `commit_id`.
    async fn commit_disk(&self, hostname: &str, commit_id: &str) -> anyhow::Result<()>;
    async fn remove_commit(&self, commit_id: &str) -> anyhow::Result<()>;
    /// Commit the disk of a running, paused VM under `commit_id` and move the
    /// VM onto a fresh writable disk on top of the commit. On error,
    /// [`LiveCommitError::committed`] says whether the commit was made.
    async fn commit_live_disk(
        &self,
        _hostname: &str,
        _commit_id: &str,
        _inst: &dyn Instance,
    ) -> Result<(), LiveCommitError> {
        Err(LiveCommitError {
            committed: false,
            error: anyhow::anyhow!("{} runtime cannot commit a running disk", self.name()),
        })
    }
    /// Take a VM's network interface down (`true`) or bring it back up.
    async fn set_quarantine(&self, _hostname: &str, _quarantined: bool) -> anyhow::Result<()> {
        Ok(())
    }
}

/// A failed [`Runtime::commit_live_disk`].
#[derive(Debug)]
pub struct LiveCommitError {
    /// The commit exists, but the VM could not be moved off the committed disk
    /// (it must not run on: it would write into the commit).
    pub committed: bool,
    pub error: anyhow::Error,
}
