//! Growing the root filesystem to its disk at boot.
//!
//! The daemon may hand the VM a root disk larger than the image's filesystem
//! (the host group's `storage_size`). An ext4 root is grown online with
//! `EXT4_IOC_RESIZE_FS`, as `resize2fs` does, so images need no e2fsprogs.

use anyhow::{Context, bail};
use dicer_types::ext4;
use std::{
    fs::File,
    os::{fd::AsRawFd, unix::fs::MetadataExt},
    path::{Path, PathBuf},
};

nix::ioctl_write_ptr!(ext4_resize_fs, b'f', 16, u64);

/// Grows the filesystem mounted at `/` to fill its block device. Returns what
/// it did.
pub fn grow_root() -> anyhow::Result<String> {
    let st = nix::sys::statfs::statfs("/").context("statfs /")?;
    if st.filesystem_type().0 as u64 != u64::from(ext4::MAGIC) {
        return Ok("not ext4, skipped".into());
    }
    let rdev = std::fs::metadata("/").context("stat /")?.dev();
    let (major, minor) = (nix::sys::stat::major(rdev), nix::sys::stat::minor(rdev));
    let sys = PathBuf::from(format!("/sys/dev/block/{major}:{minor}"));
    let dev_bytes = read_u64(&sys.join("size"))? * 512;
    let dev = device_node(&sys)?;
    let g = ext4::read_geometry(&mut File::open(&dev).with_context(|| format!("open {dev:?}"))?)
        .with_context(|| format!("read superblock of {dev:?}"))?
        .with_context(|| format!("no ext4 superblock on {dev:?}"))?;
    let blocks = dev_bytes / g.block_size;
    if blocks <= g.blocks {
        return Ok(format!("{} already fills {dev:?}", size(g.bytes())));
    }
    let root = File::open("/").context("open /")?;
    // SAFETY: the ioctl reads one u64 from the pointer.
    unsafe { ext4_resize_fs(root.as_raw_fd(), &blocks) }.context("EXT4_IOC_RESIZE_FS")?;
    Ok(format!(
        "grown from {} to {}",
        size(g.bytes()),
        size(blocks * g.block_size)
    ))
}

fn read_u64(p: &Path) -> anyhow::Result<u64> {
    let s = std::fs::read_to_string(p).with_context(|| format!("read {}", p.display()))?;
    s.trim()
        .parse()
        .with_context(|| format!("parse {}", p.display()))
}

/// `/dev/NAME` from the device's `uevent`.
fn device_node(sys: &Path) -> anyhow::Result<PathBuf> {
    let uevent = std::fs::read_to_string(sys.join("uevent"))
        .with_context(|| format!("read {}/uevent", sys.display()))?;
    match uevent.lines().find_map(|l| l.strip_prefix("DEVNAME=")) {
        Some(n) if !n.is_empty() && !n.contains("..") => Ok(Path::new("/dev").join(n)),
        _ => bail!("no DEVNAME in {}/uevent", sys.display()),
    }
}

fn size(bytes: u64) -> String {
    format!("{:.1}GiB", bytes as f64 / (1u64 << 30) as f64)
}
