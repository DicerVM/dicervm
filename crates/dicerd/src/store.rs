//! Persistent daemon state: one JSON file, rewritten atomically on change.
//! Secret values live in separate 0600 files under `secrets/`.

use anyhow::Context;
use chrono::{DateTime, Utc};
use dicer_types::node::NetworkPolicyOverride;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct NodeRecord {
    pub hostname: String,
    pub group: String,
    pub index: u32,
    /// VM address with prefix, empty for `network: none`.
    pub ip: String,
    pub cpus: u32,
    pub ram_bytes: u64,
    pub created_at: DateTime<Utc>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub persistent: bool,
    #[serde(default)]
    pub secrets: Vec<String>,
    #[serde(default)]
    pub userdata: String,
    #[serde(default)]
    pub ssh_keys: Vec<String>,
    #[serde(default)]
    pub network: Option<NetworkPolicyOverride>,
    /// The VM has no NIC (`network.mode: none`).
    #[serde(default)]
    pub offline: bool,
    #[serde(default)]
    pub image: String,
    /// Commit this VM was forked from.
    #[serde(default)]
    pub commit_id: String,
    #[serde(default)]
    pub parent_commit_id: String,
    /// Set while a persistent VM is stopped.
    #[serde(default)]
    pub stopped: bool,
    /// Memory snapshot taken by `suspend`, consumed by `restore`.
    #[serde(default)]
    pub suspended: Option<SuspendRecord>,
    /// `suspended` was taken by daemon shutdown: the next start restores it.
    #[serde(default)]
    pub suspended_on_shutdown: bool,
    /// The VM was paused when daemon shutdown suspended it.
    #[serde(default)]
    pub paused_on_shutdown: bool,
    /// Guest fix-ups for forked VMs (the agent applies them once).
    #[serde(default)]
    pub fixups: Vec<String>,
    /// Memory fork whose guest identity has not been finalised yet; its
    /// network is quarantined until then.
    #[serde(default)]
    pub finalisation_pending: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SuspendRecord {
    pub snapshot: PathBuf,
    pub memory: PathBuf,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SecretRecord {
    pub name: String,
    pub size: i64,
    pub permissions: String,
    pub uid: u32,
    pub gid: u32,
    pub modified_at: DateTime<Utc>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CommitRecord {
    pub commit_id: String,
    pub source_hostname: String,
    pub source_host_group: String,
    pub created_at: DateTime<Utc>,
    pub mode: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub labels: BTreeMap<String, String>,
    #[serde(default)]
    pub cache_key: String,
    /// Source VM's shape, used as the default for forks.
    pub cpus: u32,
    pub ram_bytes: u64,
    #[serde(default)]
    pub secrets: Vec<String>,
    #[serde(default)]
    pub tags_of_source: Vec<String>,
    #[serde(default)]
    pub network: Option<NetworkPolicyOverride>,
    #[serde(default)]
    pub image: String,
    /// Memory-mode commits: snapshot files.
    #[serde(default)]
    pub memory: Option<SuspendRecord>,
    /// Deleted by the user but still the base of a VM disk; removed once unused.
    #[serde(default)]
    pub deleted: bool,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
pub struct State {
    #[serde(default)]
    pub nodes: BTreeMap<String, NodeRecord>,
    #[serde(default)]
    pub secrets: BTreeMap<String, SecretRecord>,
    #[serde(default)]
    pub commits: BTreeMap<String, CommitRecord>,
}

pub struct Store {
    path: PathBuf,
    state: Mutex<State>,
}

impl Store {
    pub fn open(path: &Path) -> anyhow::Result<Self> {
        let state = match std::fs::read(path) {
            Ok(b) => {
                serde_json::from_slice(&b).with_context(|| format!("parse {}", path.display()))?
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => State::default(),
            Err(e) => return Err(e).with_context(|| format!("read {}", path.display())),
        };
        Ok(Self {
            path: path.to_path_buf(),
            state: Mutex::new(state),
        })
    }

    /// Read a snapshot of the state.
    pub fn read<T>(&self, f: impl FnOnce(&State) -> T) -> T {
        f(&self.state.lock().unwrap())
    }

    /// Mutate the state and persist it. The write happens under the lock so
    /// concurrent updates are serialised.
    pub fn update<T>(&self, f: impl FnOnce(&mut State) -> T) -> anyhow::Result<T> {
        let mut st = self.state.lock().unwrap();
        let out = f(&mut st);
        write_atomic(&self.path, &serde_json::to_vec_pretty(&*st)?, 0o600)?;
        Ok(out)
    }
}

/// Write via a temp file + rename.
pub fn write_atomic(path: &Path, data: &[u8], mode: u32) -> std::io::Result<()> {
    use std::{io::Write, os::unix::fs::OpenOptionsExt};
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("tmp");
    {
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(mode)
            .open(&tmp)?;
        f.write_all(data)?;
        f.sync_all()?;
    }
    std::fs::rename(tmp, path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("state.json");
        let s = Store::open(&p).unwrap();
        s.update(|st| {
            st.secrets.insert(
                "a".into(),
                SecretRecord {
                    name: "a".into(),
                    size: 1,
                    permissions: "0600".into(),
                    uid: 0,
                    gid: 0,
                    modified_at: Utc::now(),
                },
            )
        })
        .unwrap();
        let s2 = Store::open(&p).unwrap();
        assert!(s2.read(|st| st.secrets.contains_key("a")));
    }
}
