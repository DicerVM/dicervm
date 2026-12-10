//! Growing root disks past the snapshotter's fixed size.
//!
//! containerd's devmapper snapshotter creates every thin device at the pool's
//! `base_image_size` and has no per-snapshot size. A thin device's table
//! length is not part of the thin pool's data, so a device is grown by
//! reloading its table with a larger length. containerd activates devices
//! at the base size again after a host reboot, and a snapshot of a grown disk
//! (a commit or fork) starts at the base size too, so the size is checked
//! every time a disk is handed out: at least the requested size and never
//! smaller than the ext4 filesystem on it. The filesystem itself is grown by
//! the guest agent at boot.

use std::fs::File;
use std::io::{Seek, SeekFrom};
use std::path::Path;
use std::process::Command;

use anyhow::{Context, Result, bail};

/// Sizes are rounded up to this.
const ALIGN: u64 = 1 << 20;
const SECTOR: u64 = 512;

/// The size a disk needs: the larger of `requested` and the filesystem on it,
/// rounded up to a MiB.
pub(crate) fn target_size(requested: u64, fs_bytes: Option<u64>) -> u64 {
    requested.max(fs_bytes.unwrap_or(0)).div_ceil(ALIGN) * ALIGN
}

fn disk_size(path: &Path) -> Result<u64> {
    let mut f = File::open(path).with_context(|| format!("open {}", path.display()))?;
    f.seek(SeekFrom::End(0))
        .with_context(|| format!("size of {}", path.display()))
}

fn fs_bytes(path: &Path) -> Result<Option<u64>> {
    let mut f = File::open(path).with_context(|| format!("open {}", path.display()))?;
    let g = dicer_types::ext4::read_geometry(&mut f)
        .with_context(|| format!("read superblock of {}", path.display()))?;
    Ok(g.map(|g| g.bytes()))
}

/// A requested root disk size below the snapshotter's base size.
#[derive(Debug, thiserror::Error)]
#[error(
    "storage_size {} is smaller than the base disk size {}; root disks cannot shrink",
    human(*requested),
    human(*base)
)]
pub struct TooSmall {
    pub requested: u64,
    pub base: u64,
}

/// Makes the disk at `device` at least `requested` bytes (0: no request) and
/// at least as large as its filesystem. `fresh` means the disk was just
/// created: a request below its base size is an error then. Returns the size.
/// Blocking.
pub(crate) fn ensure_size(
    snapshotter: &str,
    device: &Path,
    requested: u64,
    fresh: bool,
) -> Result<u64> {
    let cur = disk_size(device)?;
    if fresh && requested > 0 && requested < cur {
        return Err(TooSmall {
            requested,
            base: cur,
        }
        .into());
    }
    let want = target_size(requested, fs_bytes(device)?);
    if want <= cur {
        tracing::debug!(device = %device.display(), size = cur, "root disk size ok");
        return Ok(cur);
    }
    match snapshotter {
        "devmapper" => grow_thin(device, want)?,
        "blockfile" => File::options()
            .write(true)
            .open(device)
            .and_then(|f| f.set_len(want))
            .with_context(|| format!("grow {}", device.display()))?,
        other => bail!("cannot grow disks of snapshotter {other}"),
    }
    tracing::info!(
        device = %device.display(),
        from = %human(cur),
        to = %human(want),
        "root disk grown"
    );
    Ok(want)
}

/// The table of a thin device with a new length (in sectors).
fn grow_table(table: &str, sectors: u64) -> Result<String> {
    let lines: Vec<&str> = table.lines().filter(|l| !l.trim().is_empty()).collect();
    let [line] = lines[..] else {
        bail!("expected one table line, got {table:?}");
    };
    let f: Vec<&str> = line.split_whitespace().collect();
    if f.len() < 5 || f[0] != "0" || f[2] != "thin" {
        bail!("not a thin device table: {line:?}");
    }
    Ok(format!("0 {sectors} thin {}", f[3..].join(" ")))
}

fn dmsetup(args: &[&str]) -> Result<String> {
    let out = Command::new("dmsetup")
        .args(args)
        .output()
        .context("run dmsetup")?;
    if !out.status.success() {
        bail!(
            "dmsetup {}: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

fn grow_thin(device: &Path, bytes: u64) -> Result<()> {
    let name = match (device.parent(), device.file_name()) {
        (Some(p), Some(n)) if p == Path::new("/dev/mapper") => n.to_string_lossy().into_owned(),
        _ => bail!("{} is not a device-mapper device", device.display()),
    };
    let table = grow_table(&dmsetup(&["table", &name])?, bytes / SECTOR)?;
    dmsetup(&["reload", &name, "--table", &table])?;
    if let Err(e) = dmsetup(&["resume", &name]) {
        let _ = dmsetup(&["clear", &name]);
        return Err(e);
    }
    Ok(())
}

fn human(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KiB", "MiB", "GiB", "TiB"];
    let mut v = bytes as f64;
    let mut i = 0;
    while v >= 1024.0 && i + 1 < UNITS.len() {
        v /= 1024.0;
        i += 1;
    }
    if v.fract() == 0.0 {
        format!("{v}{}", UNITS[i])
    } else {
        format!("{v:.1}{}", UNITS[i])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn targets() {
        assert_eq!(target_size(0, None), 0);
        assert_eq!(target_size(20 << 30, Some(10 << 30)), 20 << 30);
        assert_eq!(target_size(10 << 30, Some(20 << 30)), 20 << 30);
        assert_eq!(target_size(1, None), 1 << 20);
    }

    #[test]
    fn tables() {
        assert_eq!(
            grow_table("0 20971520 thin 252:0 61\n", 41943040).unwrap(),
            "0 41943040 thin 252:0 61"
        );
        assert_eq!(
            grow_table("0 8 thin 252:0 3 7:1", 16).unwrap(),
            "0 16 thin 252:0 3 7:1"
        );
        assert!(grow_table("0 8 linear 8:0 0", 16).is_err());
        assert!(grow_table("0 8 thin 1:0 1\n8 8 thin 1:0 2", 16).is_err());
        assert!(grow_table("", 16).is_err());
    }

    #[test]
    fn human_sizes() {
        assert_eq!(human(10 << 30), "10GiB");
        assert_eq!(human(1536 << 20), "1.5GiB");
        assert_eq!(human(100), "100B");
    }

    /// A blockfile disk holding the start of an ext4 filesystem of `fs` bytes.
    fn disk(size: u64, fs: u64) -> tempfile::NamedTempFile {
        let mut f = tempfile::NamedTempFile::new().unwrap();
        let mut sb = vec![0u8; 2048];
        sb[1024 + 0x04..1024 + 0x08].copy_from_slice(&((fs / 4096) as u32).to_le_bytes());
        sb[1024 + 0x18..1024 + 0x1c].copy_from_slice(&2u32.to_le_bytes());
        sb[1024 + 0x38..1024 + 0x3a].copy_from_slice(&0xEF53u16.to_le_bytes());
        f.write_all(&sb).unwrap();
        f.as_file().set_len(size).unwrap();
        f
    }

    #[test]
    fn grows_blockfile() {
        let f = disk(8 << 20, 8 << 20);
        let size = |f: &tempfile::NamedTempFile| f.as_file().metadata().unwrap().len();
        // Fresh disk, request below the base size.
        assert!(ensure_size("blockfile", f.path(), 4 << 20, true).is_err());
        // An existing disk is never shrunk, and not an error.
        assert_eq!(
            ensure_size("blockfile", f.path(), 4 << 20, false).unwrap(),
            8 << 20
        );
        assert_eq!(
            ensure_size("blockfile", f.path(), 16 << 20, true).unwrap(),
            16 << 20
        );
        assert_eq!(size(&f), 16 << 20);

        // A snapshot of a grown disk starts at the base size: it is grown to
        // its filesystem.
        let f = disk(8 << 20, 32 << 20);
        assert_eq!(
            ensure_size("blockfile", f.path(), 0, true).unwrap(),
            32 << 20
        );
        assert_eq!(size(&f), 32 << 20);
    }
}
