//! VM lifecycle: creating, tracking, stopping and deleting VMs.

use crate::{
    agent,
    config::{Config, HostGroupConfig, Paths},
    runtime::{BootProvider, DiskSource, Instance, LaunchSpec, Runtime},
    store::{CommitRecord, NodeRecord, Store, SuspendRecord},
};
use anyhow::Context;
use async_trait::async_trait;
use axum::http::StatusCode;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use chrono::Utc;
use dicer_agent::error::ApiError;
use dicer_net::{Ipam, Ipv4Net, Lease, NetworkSpec};
use dicer_types::{
    boot::{BootConfig, SecretFile},
    node::{
        AgentHealth, CreateNodeRequest, CreateNodeResponse, NetworkPolicyOverride, Node, NodeStatus,
    },
    server::go_arch,
};
use std::{
    collections::HashMap,
    net::Ipv4Addr,
    sync::{
        Arc, Mutex as StdMutex, Weak,
        atomic::{AtomicBool, AtomicI64, Ordering},
    },
    time::Duration,
};
use tokio::sync::{Mutex, RwLock};

/// How long a graceful stop may take before the VMM is killed.
const STOP_TIMEOUT: Duration = Duration::from_secs(30);

pub type ApiResult<T> = Result<T, ApiError>;

/// A VM the daemon knows about (running or stopped).
pub struct Vm {
    pub hostname: String,
    pub group: String,
    instance: RwLock<Option<Arc<dyn Instance>>>,
    paused: AtomicBool,
    /// Set while the daemon itself is tearing the VM down.
    stopping: AtomicBool,
    pub open_connections: AtomicI64,
    pub last_agent_call: StdMutex<Option<chrono::DateTime<Utc>>>,
    /// Serialises lifecycle operations on this VM.
    op: Mutex<()>,
}

impl Vm {
    fn new(hostname: &str, group: &str) -> Arc<Self> {
        Arc::new(Self {
            hostname: hostname.into(),
            group: group.into(),
            instance: RwLock::new(None),
            paused: AtomicBool::new(false),
            stopping: AtomicBool::new(false),
            open_connections: AtomicI64::new(0),
            last_agent_call: StdMutex::new(None),
            op: Mutex::new(()),
        })
    }

    pub async fn instance(&self) -> Option<Arc<dyn Instance>> {
        self.instance.read().await.clone()
    }

    pub fn is_paused(&self) -> bool {
        self.paused.load(Ordering::SeqCst)
    }
}

/// Counts an open agent-facing connection for `open_agent_connections`.
pub struct ConnGuard(Arc<Vm>);

impl Drop for ConnGuard {
    fn drop(&mut self) {
        self.0.open_connections.fetch_sub(1, Ordering::SeqCst);
    }
}

pub struct Manager {
    pub cfg: Config,
    pub paths: Paths,
    pub store: Store,
    pub runtime: Arc<dyn Runtime>,
    vms: RwLock<HashMap<String, Arc<Vm>>>,
    /// Per-group IPAM and hostname allocation.
    alloc: Mutex<()>,
    me: Weak<Manager>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WaitFor {
    None,
    Agent,
    Userdata,
}

impl WaitFor {
    pub fn parse(s: &str) -> Result<Self, ApiError> {
        match s {
            "" | "none" => Ok(Self::None),
            "agent" => Ok(Self::Agent),
            "userdata" => Ok(Self::Userdata),
            _ => Err(ApiError::bad_request(format!("invalid wait {s:?}"))),
        }
    }
}

/// Options for launching a VM (create and fork share this).
pub struct NewVm {
    pub group: String,
    pub req: CreateNodeRequest,
    pub disk: DiskSource,
    pub commit_id: String,
    pub fixups: Vec<String>,
}

fn not_found(host: &str) -> ApiError {
    ApiError::not_found(format!("VM {host} not found"))
}

impl Manager {
    pub fn new(cfg: Config, paths: Paths, store: Store, runtime: Arc<dyn Runtime>) -> Arc<Self> {
        Arc::new_cyclic(|me| Self {
            cfg,
            paths,
            store,
            runtime,
            vms: RwLock::default(),
            alloc: Mutex::new(()),
            me: me.clone(),
        })
    }

    fn arc(&self) -> Arc<Manager> {
        self.me.upgrade().expect("manager alive")
    }

    pub fn group(&self, name: &str) -> ApiResult<&HostGroupConfig> {
        self.cfg
            .group(name)
            .ok_or_else(|| ApiError::not_found(format!("host group {name} not found")))
    }

    pub async fn vm(&self, host: &str) -> ApiResult<Arc<Vm>> {
        self.vms
            .read()
            .await
            .get(host)
            .cloned()
            .ok_or_else(|| not_found(host))
    }

    pub fn record(&self, host: &str) -> ApiResult<NodeRecord> {
        self.store
            .read(|s| s.nodes.get(host).cloned())
            .ok_or_else(|| not_found(host))
    }

    /// The running instance for agent-facing calls; 409 if paused or stopped.
    pub async fn agent_instance(
        &self,
        host: &str,
    ) -> ApiResult<(Arc<Vm>, Arc<dyn Instance>, ConnGuard)> {
        let vm = self.vm(host).await?;
        if vm.is_paused() {
            return Err(ApiError::conflict(format!("VM {host} is paused")));
        }
        let inst = vm
            .instance()
            .await
            .ok_or_else(|| ApiError::conflict(format!("VM {host} is not running")))?;
        *vm.last_agent_call.lock().unwrap() = Some(Utc::now());
        vm.open_connections.fetch_add(1, Ordering::SeqCst);
        Ok((vm.clone(), inst, ConnGuard(vm)))
    }

    // ------------------------------------------------------------ startup

    /// Prepare groups, bring back persistent VMs, drop ephemeral ones, and
    /// create the `count` VMs each group declares.
    pub async fn start(&self) -> anyhow::Result<()> {
        for g in &self.cfg.host_groups {
            let net = g.network_spec()?;
            self.runtime
                .init_group(g, &net, &self.cfg.image_for(g))
                .await
                .with_context(|| format!("prepare host group {}", g.name))?;
        }
        let records: Vec<NodeRecord> = self.store.read(|s| s.nodes.values().cloned().collect());
        for rec in records {
            if self.cfg.group(&rec.group).is_none() {
                tracing::warn!(
                    "{}: host group {} no longer configured; leaving its record",
                    rec.hostname,
                    rec.group
                );
                continue;
            }
            let vm = Vm::new(&rec.hostname, &rec.group);
            self.vms
                .write()
                .await
                .insert(rec.hostname.clone(), vm.clone());
            if !rec.persistent {
                tracing::info!(
                    "{}: removing ephemeral VM left from the previous run",
                    rec.hostname
                );
                if let Err(e) = self.destroy(&vm, true).await {
                    tracing::warn!("{}: cleanup failed: {e:#}", rec.hostname);
                }
            } else if !rec.stopped
                && let Err(e) = self.boot(&vm, None).await
            {
                tracing::error!("{}: relaunch failed: {e:#}", rec.hostname);
            }
        }
        for g in &self.cfg.host_groups {
            for i in 1..=g.count {
                let host = format!("{}-{i}", g.name);
                if self.store.read(|s| s.nodes.contains_key(&host)) {
                    continue;
                }
                let req = CreateNodeRequest {
                    persistent: true,
                    ..Default::default()
                };
                let new = NewVm {
                    group: g.name.clone(),
                    req,
                    disk: DiskSource::Image(self.cfg.image_for(g)),
                    commit_id: String::new(),
                    fixups: vec![],
                };
                if let Err(e) = self.create_named(new, Some(host.clone())).await {
                    tracing::error!("{host}: create failed: {}", e.message);
                }
            }
        }
        Ok(())
    }

    /// Stop every VM (daemon shutdown). Persistent VMs keep their disks.
    pub async fn shutdown_all(&self) {
        let vms: Vec<_> = self.vms.read().await.values().cloned().collect();
        let futs = vms.into_iter().map(|vm| async move {
            if let Some(inst) = vm.instance().await {
                vm.stopping.store(true, Ordering::SeqCst);
                if self.cfg.graceful_shutdown && inst.request_stop().await.is_ok() {
                    let _ = tokio::time::timeout(Duration::from_secs(10), inst.wait_exit()).await;
                }
                inst.kill().await;
            }
        });
        futures::future::join_all(futs).await;
    }

    // ------------------------------------------------------------ create

    fn network_for(
        &self,
        g: &HostGroupConfig,
        ov: Option<&NetworkPolicyOverride>,
    ) -> anyhow::Result<NetworkSpec> {
        let mut spec = g.network_spec()?;
        if let Some(ov) = ov {
            if let Some(a) = &ov.allow {
                spec.allow = dicer_net::config::parse_cidrs(a)?;
            }
            if let Some(d) = &ov.drop {
                spec.drop = dicer_net::config::parse_cidrs(d)?;
            }
        }
        Ok(spec)
    }

    pub async fn create(&self, new: NewVm) -> ApiResult<CreateNodeResponse> {
        self.create_named(new, None).await
    }

    async fn create_named(
        &self,
        new: NewVm,
        name: Option<String>,
    ) -> ApiResult<CreateNodeResponse> {
        let g = self.group(&new.group)?.clone();
        let req = &new.req;
        if !req.disk_image.is_empty() {
            return Err(ApiError::bad_request("disk_image is not supported"));
        }
        if req.gpu_count > 0 {
            return Err(ApiError::bad_request("GPUs are not supported"));
        }
        let max_ram = g.ram_bytes();
        let cpus = if req.cpus > 0 {
            req.cpus as u32
        } else {
            g.vcpu
        };
        let ram = if req.ram_bytes > 0 {
            req.ram_bytes as u64
        } else {
            max_ram
        };
        if cpus > g.vcpu || ram > max_ram {
            return Err(ApiError::bad_request(format!(
                "requested {cpus} vCPU / {ram} bytes exceeds host group {} limits ({} vCPU / {max_ram} bytes)",
                g.name, g.vcpu
            )));
        }
        for s in &req.secrets {
            if !self.store.read(|st| st.secrets.contains_key(s)) {
                return Err(ApiError::bad_request(format!("secret {s} not found")));
            }
        }
        let offline = match req.network.as_ref().map(|n| n.mode.as_str()) {
            None | Some("") | Some("native") => false,
            Some("none") => true,
            Some(m) => return Err(ApiError::bad_request(format!("invalid network mode {m:?}"))),
        };
        let requested_ip = if req.ip.is_empty() {
            None
        } else {
            Some(
                req.ip
                    .split('/')
                    .next()
                    .unwrap_or_default()
                    .parse::<Ipv4Addr>()
                    .map_err(|_| ApiError::bad_request(format!("invalid ip {:?}", req.ip)))?,
            )
        };
        let net = self
            .network_for(&g, req.network.as_ref())
            .map_err(|e| ApiError::bad_request(format!("{e:#}")))?;

        // Pick a hostname and address under the allocation lock.
        let rec = {
            let _guard = self.alloc.lock().await;
            let (used_idx, used_ips): (Vec<u32>, Vec<Ipv4Addr>) = self.store.read(|s| {
                let in_group: Vec<&NodeRecord> =
                    s.nodes.values().filter(|n| n.group == g.name).collect();
                (
                    in_group.iter().map(|n| n.index).collect(),
                    in_group
                        .iter()
                        .filter_map(|n| n.ip.parse::<Ipv4Net>().ok().map(|n| n.addr()))
                        .collect(),
                )
            });
            if g.max_count > 0 && used_idx.len() as u32 >= g.max_count {
                return Err(ApiError::conflict(format!(
                    "host group {} is full ({} VMs)",
                    g.name, g.max_count
                )));
            }
            let (hostname, index) = match name {
                Some(h) => {
                    let i = crate::runtime::firecracker::host_index(&h);
                    (h, i)
                }
                None => {
                    let index = (1..).find(|i| !used_idx.contains(i)).unwrap();
                    (format!("{}-{index}", g.name), index)
                }
            };
            let ip = if offline {
                String::new()
            } else {
                let mut ipam =
                    Ipam::new(&net, used_ips).map_err(|e| ApiError::internal(e.to_string()))?;
                let lease = ipam
                    .allocate(requested_ip)
                    .map_err(|e| ApiError::bad_request(e.to_string()))?;
                lease.ip.to_string()
            };
            let mut ssh_keys = self.cfg.ssh_keys.clone();
            ssh_keys.extend(req.ssh_keys.iter().cloned());
            let rec = NodeRecord {
                hostname,
                group: g.name.clone(),
                index,
                ip,
                cpus,
                ram_bytes: ram,
                created_at: Utc::now(),
                tags: dedup(req.tags.clone()),
                persistent: req.persistent,
                secrets: req.secrets.clone(),
                userdata: if req.userdata.is_empty() {
                    g.userdata()
                        .map_err(|e| ApiError::internal(format!("{e:#}")))?
                } else {
                    req.userdata.clone()
                },
                ssh_keys,
                network: req.network.clone(),
                offline,
                image: self.cfg.image_for(&g),
                commit_id: new.commit_id.clone(),
                parent_commit_id: String::new(),
                stopped: false,
                suspended: None,
                fixups: new.fixups.clone(),
            };
            self.store
                .update(|s| s.nodes.insert(rec.hostname.clone(), rec.clone()))?;
            rec
        };
        let vm = Vm::new(&rec.hostname, &rec.group);
        self.vms
            .write()
            .await
            .insert(rec.hostname.clone(), vm.clone());
        if let Err(e) = self.boot_with_disk(&vm, None, new.disk).await {
            tracing::error!("{}: launch failed: {e:#}", rec.hostname);
            let _ = self.destroy(&vm, true).await;
            return Err(ApiError::internal(format!(
                "launch {}: {e:#}",
                rec.hostname
            )));
        }
        Ok(self.create_response(&rec))
    }

    pub fn create_response(&self, rec: &NodeRecord) -> CreateNodeResponse {
        CreateNodeResponse {
            hostname: rec.hostname.clone(),
            host_group: rec.group.clone(),
            ip: rec.ip.clone(),
            created_at: rec.created_at,
            arch: go_arch().into(),
            persistent: rec.persistent,
        }
    }

    /// Wait until the agent answers (and userdata finished, if asked). On
    /// timeout the VM is deleted and 408 returned.
    pub async fn wait_ready(&self, host: &str, wait: WaitFor, timeout: Duration) -> ApiResult<()> {
        if wait == WaitFor::None {
            return Ok(());
        }
        let ok = tokio::time::timeout(timeout, async {
            loop {
                if let Ok(vm) = self.vm(host).await
                    && let Some(inst) = vm.instance().await
                    && let Ok(h) = agent::get_json::<AgentHealth>(inst.as_ref(), "/v1/health").await
                    && (wait == WaitFor::Agent || h.userdata_ran)
                {
                    return Ok(h);
                }
                if self.vm(host).await.is_err() {
                    return Err(ApiError::internal(format!(
                        "VM {host} went away while starting"
                    )));
                }
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        })
        .await;
        match ok {
            Ok(r) => r.map(|_| ()),
            Err(_) => {
                let _ = self.delete(host, true).await;
                Err(ApiError::new(
                    StatusCode::REQUEST_TIMEOUT,
                    format!("timed out waiting for {host}"),
                ))
            }
        }
    }

    /// Start (or restore) a VM from its record.
    async fn boot(&self, vm: &Arc<Vm>, restore: Option<SuspendRecord>) -> anyhow::Result<()> {
        let rec = self
            .record(&vm.hostname)
            .map_err(|e| anyhow::anyhow!(e.message))?;
        let disk = if rec.commit_id.is_empty() {
            DiskSource::Image(rec.image.clone())
        } else {
            DiskSource::Commit(rec.commit_id.clone())
        };
        self.boot_with_disk(vm, restore, disk).await
    }

    async fn boot_with_disk(
        &self,
        vm: &Arc<Vm>,
        restore: Option<SuspendRecord>,
        disk: DiskSource,
    ) -> anyhow::Result<()> {
        let rec = self
            .record(&vm.hostname)
            .map_err(|e| anyhow::anyhow!(e.message))?;
        let g = self
            .cfg
            .group(&rec.group)
            .context("host group missing")?
            .clone();
        let network = if rec.offline {
            None
        } else {
            let spec = self.network_for(&g, rec.network.as_ref())?;
            let ip: Ipv4Net = rec.ip.parse().context("stored IP")?;
            let gateway = match spec.mode {
                dicer_net::Mode::Bridge => spec.gateway.map(|g| g.addr()).context("gateway")?,
                // /30: network, gateway, VM, broadcast.
                dicer_net::Mode::Isolated => Ipv4Addr::from(u32::from(ip.network()) + 1),
            };
            Some((spec, Lease { ip, gateway }))
        };
        let spec = LaunchSpec {
            hostname: rec.hostname.clone(),
            group: g,
            vcpus: rec.cpus,
            ram_bytes: rec.ram_bytes,
            network,
            disk,
            restore,
            boot: Arc::new(Boot(self.me.clone())),
        };
        let inst = self.runtime.launch(spec).await?;
        vm.paused.store(false, Ordering::SeqCst);
        vm.stopping.store(false, Ordering::SeqCst);
        *vm.instance.write().await = Some(inst.clone());
        self.store.update(|s| {
            if let Some(n) = s.nodes.get_mut(&rec.hostname) {
                n.stopped = false;
            }
        })?;
        // Watch for the VM going away on its own (guest reboot/poweroff, crash).
        let me = self.arc();
        let vm2 = vm.clone();
        tokio::spawn(async move {
            inst.wait_exit().await;
            me.on_exit(&vm2, &inst).await;
        });
        Ok(())
    }

    async fn on_exit(&self, vm: &Arc<Vm>, inst: &Arc<dyn Instance>) {
        {
            let mut cur = vm.instance.write().await;
            match &*cur {
                Some(c) if Arc::ptr_eq(c, inst) => *cur = None,
                _ => return, // replaced or already cleared
            }
        }
        if vm.stopping.load(Ordering::SeqCst) {
            return; // the daemon is handling it
        }
        let Ok(rec) = self.record(&vm.hostname) else {
            return;
        };
        if rec.persistent {
            tracing::info!("{}: stopped", vm.hostname);
            self.mark_stopped(vm, &rec).await;
        } else {
            tracing::info!("{}: exited; removing ephemeral VM", vm.hostname);
            let _ = self.destroy(vm, true).await;
        }
    }

    async fn mark_stopped(&self, vm: &Arc<Vm>, rec: &NodeRecord) {
        let net = self
            .cfg
            .group(&rec.group)
            .and_then(|g| self.network_for(g, rec.network.as_ref()).ok());
        if let Err(e) = self
            .runtime
            .release_network(&vm.hostname, net.as_ref())
            .await
        {
            tracing::warn!("{}: release network: {e:#}", vm.hostname);
        }
        let _ = self.store.update(|s| {
            if let Some(n) = s.nodes.get_mut(&vm.hostname) {
                n.stopped = true;
            }
        });
        vm.paused.store(false, Ordering::SeqCst);
    }

    /// Daemon shutdown, after [`Manager::shutdown_all`]: removes every VM's
    /// network interface (TAP, or namespace + veth in isolated mode) and
    /// policy chain, then each group's NAT chain and bridge.
    ///
    /// Nothing needs them once the VMMs are gone, and `start` re-creates
    /// them (`init_group`, then `launch` per VM), so a restart is the same
    /// either way. Tearing down keeps a stopped daemon from leaving routes
    /// and forwarding rules for addresses no VM answers on, and from
    /// orphaning them for good when a group is removed from the config
    /// before the next start. Errors are logged; the next start (or
    /// `dicer up --force`) cleans up whatever is left.
    pub async fn release_host_network(&self) {
        let records: Vec<NodeRecord> = self.store.read(|s| s.nodes.values().cloned().collect());
        for rec in records.iter().filter(|r| !r.offline) {
            let Some(g) = self.cfg.group(&rec.group) else {
                continue;
            };
            let net = self.network_for(g, rec.network.as_ref()).ok();
            if let Err(e) = self
                .runtime
                .release_network(&rec.hostname, net.as_ref())
                .await
            {
                tracing::warn!("{}: release network: {e:#}", rec.hostname);
            }
        }
        for g in &self.cfg.host_groups {
            let res = match g.network_spec() {
                Ok(net) => self.runtime.teardown_group(&net).await,
                Err(e) => Err(e),
            };
            if let Err(e) = res {
                tracing::warn!("host group {}: tear down network: {e:#}", g.name);
            }
        }
    }

    // ------------------------------------------------------------ delete / stop

    pub async fn delete(&self, host: &str, force: bool) -> ApiResult<bool> {
        let vm = self.vm(host).await?;
        // Run detached so a client disconnect can't abort a half-done teardown.
        let me = self.arc();
        tokio::spawn(async move { me.destroy(&vm, force).await })
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(|e| ApiError::internal(format!("{e:#}")))
    }

    /// Stop the VM and remove everything belonging to it.
    async fn destroy(&self, vm: &Arc<Vm>, force: bool) -> anyhow::Result<bool> {
        let _op = vm.op.lock().await;
        vm.stopping.store(true, Ordering::SeqCst);
        self.stop_instance(vm, !force).await;
        let rec = self.record(&vm.hostname).ok();
        let net = rec.as_ref().and_then(|r| {
            self.cfg
                .group(&r.group)
                .and_then(|g| self.network_for(g, r.network.as_ref()).ok())
        });
        if rec.as_ref().is_some_and(|r| !r.offline)
            && let Err(e) = self
                .runtime
                .release_network(&vm.hostname, net.as_ref())
                .await
        {
            tracing::warn!("{}: release network: {e:#}", vm.hostname);
        }
        let disk_removed = match self.runtime.remove_disk(&vm.hostname).await {
            Ok(()) => true,
            Err(e) => {
                tracing::warn!("{}: remove disk: {e:#}", vm.hostname);
                false
            }
        };
        if let Some(r) = &rec
            && let Some(s) = &r.suspended
        {
            let _ = std::fs::remove_file(&s.snapshot);
            let _ = std::fs::remove_file(&s.memory);
        }
        self.store.update(|s| s.nodes.remove(&vm.hostname))?;
        self.vms.write().await.remove(&vm.hostname);
        self.gc_commits().await;
        Ok(disk_removed)
    }

    /// Stop the VMM, gracefully if asked. Leaves the record alone.
    async fn stop_instance(&self, vm: &Arc<Vm>, graceful: bool) {
        let Some(inst) = vm.instance.write().await.take() else {
            return;
        };
        if vm.is_paused() {
            let _ = inst.resume().await;
        }
        if graceful && self.cfg.graceful_shutdown && inst.request_stop().await.is_ok() {
            if tokio::time::timeout(STOP_TIMEOUT, inst.wait_exit())
                .await
                .is_ok()
            {
                return;
            }
            tracing::warn!(
                "{}: did not stop within {STOP_TIMEOUT:?}; killing",
                vm.hostname
            );
        }
        inst.kill().await;
    }

    /// `POST /vm/{h}/shutdown`: stop the guest. Persistent VMs become
    /// `Stopped`; ephemeral ones are removed.
    pub async fn shutdown(&self, host: &str, force: bool) -> ApiResult<()> {
        // Run detached so a client disconnect can't abort a half-done stop.
        let me = self.arc();
        let host = host.to_string();
        tokio::spawn(async move { me.shutdown_inner(&host, force).await })
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
    }

    async fn shutdown_inner(&self, host: &str, force: bool) -> ApiResult<()> {
        let vm = self.vm(host).await?;
        let rec = self.record(host)?;
        if !rec.persistent {
            self.destroy(&vm, force)
                .await
                .map_err(|e| ApiError::internal(format!("{e:#}")))?;
            return Ok(());
        }
        let _op = vm.op.lock().await;
        if vm.instance().await.is_none() {
            return Ok(());
        }
        vm.stopping.store(true, Ordering::SeqCst);
        self.stop_instance(&vm, !force).await;
        self.mark_stopped(&vm, &rec).await;
        Ok(())
    }

    /// `POST /vm/{h}/relaunch`.
    pub async fn relaunch(&self, host: &str) -> ApiResult<CreateNodeResponse> {
        let vm = self.vm(host).await?;
        let rec = self.record(host)?;
        let _op = vm.op.lock().await;
        if vm.instance().await.is_some() {
            return Err(ApiError::conflict(format!("VM {host} is already running")));
        }
        if rec.suspended.is_some() {
            return Err(ApiError::conflict(format!(
                "VM {host} is suspended; use restore"
            )));
        }
        self.boot(&vm, None)
            .await
            .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        Ok(self.create_response(&rec))
    }

    pub async fn pause(&self, host: &str) -> ApiResult<()> {
        let vm = self.vm(host).await?;
        let _op = vm.op.lock().await;
        let inst = vm
            .instance()
            .await
            .ok_or_else(|| ApiError::conflict(format!("VM {host} is not running")))?;
        if !vm.is_paused() {
            inst.pause()
                .await
                .map_err(|e| ApiError::internal(format!("{e:#}")))?;
            vm.paused.store(true, Ordering::SeqCst);
        }
        Ok(())
    }

    pub async fn resume(&self, host: &str) -> ApiResult<()> {
        let vm = self.vm(host).await?;
        let _op = vm.op.lock().await;
        let inst = vm
            .instance()
            .await
            .ok_or_else(|| ApiError::conflict(format!("VM {host} is not running")))?;
        if vm.is_paused() {
            inst.resume()
                .await
                .map_err(|e| ApiError::internal(format!("{e:#}")))?;
            vm.paused.store(false, Ordering::SeqCst);
        }
        Ok(())
    }

    /// Snapshot memory to disk and stop the VMM (persistent VMs only).
    pub async fn suspend(&self, host: &str) -> ApiResult<()> {
        if !self.runtime.supports_snapshots() {
            return Err(ApiError::new(
                StatusCode::NOT_IMPLEMENTED,
                "suspend is not supported by this runtime",
            ));
        }
        let vm = self.vm(host).await?;
        let rec = self.record(host)?;
        if !rec.persistent {
            return Err(ApiError::bad_request(
                "only persistent VMs can be suspended",
            ));
        }
        let _op = vm.op.lock().await;
        let inst = vm
            .instance()
            .await
            .ok_or_else(|| ApiError::conflict(format!("VM {host} is not running")))?;
        let dir = self.paths.snapshots_dir().join(host);
        std::fs::create_dir_all(&dir).map_err(|e| ApiError::internal(e.to_string()))?;
        let snap = SuspendRecord {
            snapshot: dir.join("vm.snap"),
            memory: dir.join("vm.mem"),
        };
        if !vm.is_paused() {
            inst.pause()
                .await
                .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        }
        if let Err(e) = inst.snapshot(&snap.snapshot, &snap.memory).await {
            let _ = inst.resume().await;
            return Err(ApiError::internal(format!("{e:#}")));
        }
        vm.stopping.store(true, Ordering::SeqCst);
        vm.instance.write().await.take();
        inst.kill().await;
        // Keep the TAP: the restored VM expects the same device.
        self.store
            .update(|s| {
                if let Some(n) = s.nodes.get_mut(host) {
                    n.stopped = true;
                    n.suspended = Some(snap.clone());
                }
            })
            .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        vm.paused.store(false, Ordering::SeqCst);
        Ok(())
    }

    pub async fn restore(&self, host: &str) -> ApiResult<()> {
        let vm = self.vm(host).await?;
        let rec = self.record(host)?;
        let snap = rec
            .suspended
            .clone()
            .ok_or_else(|| ApiError::conflict(format!("VM {host} is not suspended")))?;
        let _op = vm.op.lock().await;
        self.boot(&vm, Some(snap.clone()))
            .await
            .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        let _ = std::fs::remove_file(&snap.snapshot);
        let _ = std::fs::remove_file(&snap.memory);
        let _ = self.store.update(|s| {
            if let Some(n) = s.nodes.get_mut(host) {
                n.suspended = None;
            }
        });
        Ok(())
    }

    // ------------------------------------------------------------ listing

    pub async fn status(&self, host: &str) -> NodeStatus {
        match self.vms.read().await.get(host) {
            Some(vm) if vm.is_paused() => NodeStatus::Paused,
            Some(vm) if vm.instance().await.is_some() => NodeStatus::Running,
            _ => NodeStatus::Stopped,
        }
    }

    pub async fn node(&self, rec: &NodeRecord) -> Node {
        let last = match self.vms.read().await.get(&rec.hostname) {
            Some(vm) => *vm.last_agent_call.lock().unwrap(),
            None => None,
        };
        Node {
            hostname: rec.hostname.clone(),
            host_group: rec.group.clone(),
            ip: rec.ip.clone(),
            ram_bytes: rec.ram_bytes as i64,
            cpus: rec.cpus as i64,
            created_at: rec.created_at,
            last_agent_call: last,
            arch: go_arch().into(),
            tags: rec.tags.clone(),
            status: Some(self.status(&rec.hostname).await),
            persistent: rec.persistent,
            fork_finalisation_pending: false,
        }
    }

    pub async fn nodes(
        &self,
        group: Option<&str>,
        tag: Option<&str>,
        tag_prefix: Option<&str>,
    ) -> Vec<Node> {
        let recs: Vec<NodeRecord> = self.store.read(|s| {
            s.nodes
                .values()
                .filter(|n| group.is_none_or(|g| n.group == g))
                .filter(|n| tag.is_none_or(|t| n.tags.iter().any(|x| x == t)))
                .filter(|n| tag_prefix.is_none_or(|p| n.tags.iter().any(|x| x.starts_with(p))))
                .cloned()
                .collect()
        });
        let mut out = Vec::with_capacity(recs.len());
        for r in &recs {
            out.push(self.node(r).await);
        }
        out.sort_by(|a, b| {
            a.created_at
                .cmp(&b.created_at)
                .then(a.hostname.cmp(&b.hostname))
        });
        out
    }

    // ------------------------------------------------------------ secrets

    pub fn secret_file(&self, name: &str) -> std::path::PathBuf {
        self.paths.secrets_dir().join(name)
    }

    /// Ask running VMs that use `name` to re-sync their secrets (best effort).
    pub async fn sync_secret(&self, name: &str) {
        let hosts: Vec<String> = self.store.read(|s| {
            s.nodes
                .values()
                .filter(|n| n.secrets.iter().any(|x| x == name))
                .map(|n| n.hostname.clone())
                .collect()
        });
        for h in hosts {
            if let Ok(vm) = self.vm(&h).await
                && let Some(inst) = vm.instance().await
                && let Err(e) = agent::post_empty(inst.as_ref(), "/v1/secrets/sync").await
            {
                tracing::debug!("{h}: secret sync: {e:#}");
            }
        }
    }

    // ------------------------------------------------------------ commits

    pub async fn commit(
        &self,
        host: &str,
        req: dicer_types::commit::CommitRequest,
    ) -> ApiResult<CommitRecord> {
        let mode = if req.mode.is_empty() {
            "disk"
        } else {
            req.mode.as_str()
        };
        if mode != "disk" {
            return Err(ApiError::new(
                StatusCode::NOT_IMPLEMENTED,
                format!("{mode} commits are not supported yet"),
            ));
        }
        let vm = self.vm(host).await?;
        let rec = self.record(host)?;
        let _op = vm.op.lock().await;
        if !rec.persistent || vm.instance().await.is_some() {
            return Err(ApiError::conflict("source VM must be stopped"));
        }
        let id = new_commit_id(host);
        self.runtime
            .commit_disk(host, &id)
            .await
            .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        let commit = CommitRecord {
            commit_id: id.clone(),
            source_hostname: host.into(),
            source_host_group: rec.group.clone(),
            created_at: Utc::now(),
            mode: mode.into(),
            tags: req.tags,
            labels: req.labels,
            cache_key: req.cache_key.trim().to_string(),
            cpus: rec.cpus,
            ram_bytes: rec.ram_bytes,
            secrets: rec.secrets.clone(),
            tags_of_source: rec.tags.clone(),
            network: rec.network.clone(),
            image: rec.image.clone(),
            memory: None,
            deleted: false,
        };
        self.store
            .update(|s| {
                s.commits.insert(id.clone(), commit.clone());
                // The source VM's disk now sits on top of the commit.
                if let Some(n) = s.nodes.get_mut(host) {
                    n.parent_commit_id = n.commit_id.clone();
                    n.commit_id = id.clone();
                }
            })
            .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        Ok(commit)
    }

    /// Delete a commit. If a VM disk still builds on it, it is hidden and
    /// removed later, once nothing uses it.
    pub async fn delete_commit(&self, id: &str) -> ApiResult<()> {
        let found = self
            .store
            .update(|s| match s.commits.get_mut(id) {
                Some(c) if !c.deleted => {
                    c.deleted = true;
                    true
                }
                _ => false,
            })
            .map_err(|e| ApiError::internal(format!("{e:#}")))?;
        if !found {
            return Err(ApiError::not_found(format!("commit {id} not found")));
        }
        self.gc_commits().await;
        Ok(())
    }

    /// Remove deleted commits that no VM (or other commit) depends on.
    pub async fn gc_commits(&self) {
        let candidates: Vec<String> = self.store.read(|s| {
            s.commits
                .values()
                .filter(|c| c.deleted)
                .filter(|c| {
                    !s.nodes
                        .values()
                        .any(|n| n.commit_id == c.commit_id || n.parent_commit_id == c.commit_id)
                })
                .map(|c| c.commit_id.clone())
                .collect()
        });
        for id in candidates {
            match self.runtime.remove_commit(&id).await {
                Ok(()) => {
                    let _ = self.store.update(|s| s.commits.remove(&id));
                }
                Err(e) => tracing::debug!("commit {id}: not removed yet: {e:#}"),
            }
        }
    }
}

fn new_commit_id(host: &str) -> String {
    use rand::Rng;
    let b: [u8; 8] = rand::rng().random();
    let clean: String = host.chars().filter(|c| c.is_ascii_alphanumeric()).collect();
    format!(
        "cmt-{clean}-{}",
        b.iter().map(|x| format!("{x:02x}")).collect::<String>()
    )
}

pub fn dedup(mut v: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    v.retain(|t| !t.is_empty() && seen.insert(t.clone()));
    v
}

/// Serves boot configuration for VMs of this manager.
struct Boot(Weak<Manager>);

#[async_trait]
impl BootProvider for Boot {
    async fn boot_config(&self, hostname: &str) -> Option<BootConfig> {
        let m = self.0.upgrade()?;
        let rec = m.record(hostname).ok()?;
        let g = m.cfg.group(&rec.group)?;
        let net = m.network_for(g, rec.network.as_ref()).ok();
        let gateway = match (&net, rec.ip.parse::<Ipv4Net>()) {
            (Some(n), Ok(ip)) => match n.mode {
                dicer_net::Mode::Bridge => {
                    n.gateway.map(|g| g.addr().to_string()).unwrap_or_default()
                }
                dicer_net::Mode::Isolated => {
                    Ipv4Addr::from(u32::from(ip.network()) + 1).to_string()
                }
            },
            _ => String::new(),
        };
        Some(BootConfig {
            hostname: rec.hostname.clone(),
            ip: rec.ip.clone(),
            gateway,
            dns_servers: net
                .map(|n| n.effective_dns().iter().map(|d| d.to_string()).collect())
                .unwrap_or_default(),
            userdata: rec.userdata.clone(),
            ssh_keys: rec.ssh_keys.clone(),
            fixups: rec.fixups.clone(),
        })
    }

    async fn secrets(&self, hostname: &str) -> Vec<SecretFile> {
        let Some(m) = self.0.upgrade() else {
            return vec![];
        };
        let Ok(rec) = m.record(hostname) else {
            return vec![];
        };
        rec.secrets
            .iter()
            .filter_map(|name| {
                let meta = m.store.read(|s| s.secrets.get(name).cloned())?;
                let data = std::fs::read(m.secret_file(name)).ok()?;
                Some(SecretFile {
                    name: name.clone(),
                    data: B64.encode(data),
                    permissions: meta.permissions,
                    uid: meta.uid,
                    gid: meta.gid,
                })
            })
            .collect()
    }

    async fn userdata_done(&self, hostname: &str, exit_code: i32) {
        tracing::info!("{hostname}: userdata finished with exit code {exit_code}");
    }
}
