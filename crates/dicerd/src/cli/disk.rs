//! `dicer disk`: VM root disks (devmapper snapshots `dicer/<hostname>`).
//! These commands talk to containerd directly; the daemon is only asked
//! whether VMs are running.

use super::client::{Client, ConnArgs};
use super::image::ContainerdArgs;
use super::output::{ibytes, print_json, table};
use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use dicer_types::node::{Node, NodeStatus};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Seek, SeekFrom, Write},
    path::{Path, PathBuf},
};

#[derive(Subcommand)]
pub enum DiskCmd {
    /// List VM root disks.
    #[command(visible_alias = "ls")]
    List(ListArgs),
    /// Copy a stopped VM's root disk to a raw (sparse) image file.
    Export(ExportArgs),
}

#[derive(Args)]
pub struct ListArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub ctr: ContainerdArgs,
}

#[derive(Args)]
pub struct ExportArgs {
    /// VM hostname (or friendly name, when the daemon is reachable).
    pub vm: String,
    /// Output file (default: HOSTNAME.img).
    #[arg(long, short = 'o')]
    pub output: Option<PathBuf>,
    /// Export even when the VM is running or its state cannot be checked.
    /// The copy of a running VM's disk may be inconsistent.
    #[arg(long, short = 'f')]
    pub force: bool,
    #[command(flatten)]
    pub ctr: ContainerdArgs,
}

/// The daemon's VMs, or why they could not be listed.
async fn daemon_nodes(conn: &ConnArgs) -> Result<Vec<Node>, String> {
    let c = Client::from_args(conn).map_err(|e| format!("{e:#}"))?;
    c.nodes(None).await.map_err(|e| format!("{e:#}"))
}

fn status_name(s: Option<NodeStatus>) -> &'static str {
    match s {
        Some(NodeStatus::Running) | None => "Running",
        Some(NodeStatus::Paused) => "Paused",
        Some(NodeStatus::Stopped) => "Stopped",
    }
}

/// Size of a block device or file.
fn device_size(p: &Path) -> Option<u64> {
    let mut f = File::open(p).ok()?;
    f.seek(SeekFrom::End(0)).ok()
}

pub async fn run(conn: &ConnArgs, cmd: DiskCmd) -> anyhow::Result<i32> {
    match cmd {
        DiskCmd::List(a) => list(conn, &a).await,
        DiskCmd::Export(a) => export(conn, &a).await,
    }
}

async fn list(conn: &ConnArgs, a: &ListArgs) -> anyhow::Result<i32> {
    let svc = a.ctr.connect("disk list").await?;
    let disks = svc.list_root_disks().await?;
    // Name the image or commit each disk was made from.
    let images: HashMap<String, String> = svc
        .list_images()
        .await
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| i.chain_id.map(|c| (c, i.reference)))
        .collect();
    let base = |parent: &str| -> String {
        if let Some(c) = parent.strip_prefix("dicer/commit/") {
            format!("commit {c}")
        } else {
            images.get(parent).cloned().unwrap_or_else(|| parent.into())
        }
    };
    let nodes = daemon_nodes(conn).await;
    if let Err(e) = &nodes {
        eprintln!("Warning: VM states unknown: {e}");
    }
    let vm_state = |key: &str| -> String {
        match &nodes {
            Ok(n) => match n.iter().find(|n| n.hostname == key) {
                Some(n) => status_name(n.status).into(),
                // Another daemon's VM, or a disk left behind.
                None => "not in daemon".into(),
            },
            Err(_) => "unknown".into(),
        }
    };
    if a.json {
        let v: Vec<_> = disks
            .iter()
            .map(|d| {
                serde_json::json!({
                    "vm": d.key,
                    "snapshot": d.snapshot,
                    "parent": d.parent,
                    "base": base(&d.parent),
                    "device": d.device,
                    "size": d.device.as_deref().and_then(device_size),
                    "used": d.usage,
                    "vm_status": vm_state(&d.key),
                })
            })
            .collect();
        print_json(&v)?;
        return Ok(0);
    }
    let rows: Vec<Vec<String>> = disks
        .iter()
        .map(|d| {
            vec![
                d.key.clone(),
                vm_state(&d.key),
                d.snapshot.clone(),
                d.device
                    .as_deref()
                    .and_then(device_size)
                    .map(ibytes)
                    .unwrap_or_else(|| "-".into()),
                d.usage.map(ibytes).unwrap_or_else(|| "-".into()),
                d.device
                    .as_ref()
                    .map(|p| p.display().to_string())
                    .unwrap_or_else(|| "-".into()),
                base(&d.parent),
            ]
        })
        .collect();
    table(
        &["VM", "STATUS", "SNAPSHOT", "SIZE", "USED", "DEVICE", "BASE"],
        &rows,
    );
    Ok(0)
}

/// Which disk to export, after asking the daemon about the VM.
async fn export_key(conn: &ConnArgs, a: &ExportArgs) -> anyhow::Result<String> {
    match daemon_nodes(conn).await {
        Ok(nodes) => {
            let found = nodes.iter().find(|n| n.hostname == a.vm).or_else(|| {
                nodes
                    .iter()
                    .find(|n| n.tags.iter().any(|t| *t == format!("name={}", a.vm)))
            });
            match found {
                Some(n) => {
                    if n.status != Some(NodeStatus::Stopped) && !a.force {
                        bail!(
                            "{} is {}; stop it first (dicer vm shutdown {}) or pass --force",
                            n.hostname,
                            status_name(n.status).to_lowercase(),
                            n.hostname
                        );
                    }
                    Ok(n.hostname.clone())
                }
                // A disk the daemon does not know is not in use by it.
                None => Ok(a.vm.clone()),
            }
        }
        Err(e) if a.force => {
            eprintln!("Warning: cannot check the VM's state: {e}");
            Ok(a.vm.clone())
        }
        Err(e) => bail!(
            "cannot check that {} is stopped ({e}); pass --force to export anyway",
            a.vm
        ),
    }
}

async fn export(conn: &ConnArgs, a: &ExportArgs) -> anyhow::Result<i32> {
    let svc = a.ctr.connect("disk export").await?;
    let key = export_key(conn, a).await?;
    let device = svc.root_disk_device(&key).await?;
    let output = a
        .output
        .clone()
        .unwrap_or_else(|| PathBuf::from(format!("{key}.img")));
    let src = device.clone();
    let dst = output.clone();
    let (size, written) = tokio::task::spawn_blocking(move || -> anyhow::Result<(u64, u64)> {
        let mut input = File::open(&src).with_context(|| format!("open {}", src.display()))?;
        let mut out = File::create(&dst).with_context(|| format!("create {}", dst.display()))?;
        let r = sparse_copy(&mut input, &mut out);
        if r.is_err() {
            let _ = std::fs::remove_file(&dst);
        }
        r.with_context(|| format!("copy {} to {}", src.display(), dst.display()))
    })
    .await??;
    println!(
        "Exported {key} ({}) from {} to {} ({} of data)",
        ibytes(size),
        device.display(),
        output.display(),
        ibytes(written)
    );
    Ok(0)
}

/// Block size for finding holes: zero blocks are skipped, not written.
const HOLE: usize = 64 << 10;

/// Copy `input` to `out`, leaving all-zero blocks as holes. Returns the
/// total size and the bytes actually written.
pub fn sparse_copy(input: &mut impl Read, out: &mut File) -> std::io::Result<(u64, u64)> {
    let mut buf = vec![0u8; 4 << 20];
    let zeros = vec![0u8; HOLE];
    let mut size = 0u64;
    let mut written = 0u64;
    loop {
        // Fill the buffer as far as possible so blocks stay aligned.
        let mut n = 0;
        while n < buf.len() {
            match input.read(&mut buf[n..]) {
                Ok(0) => break,
                Ok(k) => n += k,
                Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
                Err(e) => return Err(e),
            }
        }
        if n == 0 {
            break;
        }
        for block in buf[..n].chunks(HOLE) {
            if block == &zeros[..block.len()] {
                out.seek(SeekFrom::Current(block.len() as i64))?;
            } else {
                out.write_all(block)?;
                written += block.len() as u64;
            }
        }
        size += n as u64;
        if n < buf.len() {
            break;
        }
    }
    // A trailing hole needs the length set explicitly.
    out.set_len(size)?;
    out.sync_all()?;
    Ok((size, written))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::MetadataExt;

    #[test]
    fn sparse_copy_keeps_data_and_makes_holes() {
        let dir = tempfile::tempdir().unwrap();
        let mut data = vec![0u8; 16 << 20];
        data[100] = 1;
        data[(5 << 20) + 7] = 2;
        // Ends in a long hole, and the length is not a block multiple.
        data.truncate((16 << 20) - 123);
        let p = dir.path().join("out.img");
        let mut out = File::create(&p).unwrap();
        let (size, written) = sparse_copy(&mut &data[..], &mut out).unwrap();
        assert_eq!(size, data.len() as u64);
        assert_eq!(written, 2 * HOLE as u64);
        drop(out);
        assert_eq!(std::fs::read(&p).unwrap(), data);
        // Most of the file is holes (where the filesystem supports them).
        let blocks = std::fs::metadata(&p).unwrap().blocks() * 512;
        assert!(blocks < data.len() as u64 / 2, "{blocks} bytes allocated");
    }

    #[test]
    fn empty_input() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("e.img");
        let mut out = File::create(&p).unwrap();
        assert_eq!(sparse_copy(&mut &[][..], &mut out).unwrap(), (0, 0));
        assert_eq!(std::fs::metadata(&p).unwrap().len(), 0);
    }
}
