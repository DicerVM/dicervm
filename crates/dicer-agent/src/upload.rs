//! `dicer-agent upload check|finalise|abort`: the guest half of the SlicerVM Go
//! SDK's chunked copy. The SDK uploads chunks plus `manifest.json` into a
//! `.slicer-upload-<id>` directory, then runs `finalise` through exec.

use crate::cp::{create_parents, extract_tar, place_v1};
use anyhow::{Context, bail};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use std::{
    fs::File,
    io::{BufReader, Read},
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};

#[derive(Debug, Deserialize)]
struct Chunk {
    index: u32,
    size: u64,
    sha256: String,
}

#[derive(Debug, Deserialize)]
struct Manifest {
    version: u32,
    mode: String,
    destination: String,
    #[serde(default)]
    permissions: String,
    #[serde(default)]
    copy_semantics: String,
    #[serde(default)]
    source_name: String,
    #[serde(default)]
    source_type: String,
    #[serde(default)]
    copy_contents: bool,
    chunks: Vec<Chunk>,
}

pub fn check() {
    // Advertise manifest v2 (cp-v1 placement semantics).
    println!("chunked-copy-v1 chunked-copy-v2");
}

pub fn abort(manifest: &Path) -> anyhow::Result<()> {
    let session = session_dir(manifest)?;
    match std::fs::remove_dir_all(&session) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        _ => Ok(()),
    }
}

/// Refuse to touch anything that is not a `.slicer-upload-*` session directory.
fn session_dir(manifest: &Path) -> anyhow::Result<PathBuf> {
    let dir = manifest
        .parent()
        .context("manifest has no parent directory")?;
    let name = dir
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    if !name.starts_with(".slicer-upload-") {
        bail!("{} is not an upload session directory", dir.display());
    }
    Ok(dir.to_path_buf())
}

pub fn finalise(manifest_path: &Path, uid: Option<u32>, gid: Option<u32>) -> anyhow::Result<()> {
    let session = session_dir(manifest_path)?;
    let m: Manifest =
        serde_json::from_reader(File::open(manifest_path)?).context("read manifest")?;
    if m.version != 1 && m.version != 2 {
        bail!("unsupported copy manifest version: {}", m.version);
    }
    if m.mode != "binary" && m.mode != "tar" {
        bail!("invalid copy mode: {:?}", m.mode);
    }
    // Verify every chunk before writing anything.
    let mut chunks = m.chunks.iter().collect::<Vec<_>>();
    chunks.sort_by_key(|c| c.index);
    let paths: Vec<PathBuf> = chunks
        .iter()
        .map(|c| session.join("chunks").join(format!("{:06}.chunk", c.index)))
        .collect();
    for (c, p) in chunks.iter().zip(&paths) {
        let mut h = Sha256::new();
        let n = std::io::copy(
            &mut File::open(p).with_context(|| format!("open {}", p.display()))?,
            &mut h,
        )?;
        if n != c.size {
            bail!("chunk {} has {n} bytes, expected {}", c.index, c.size);
        }
        if !hex::encode(h.finalize()).eq_ignore_ascii_case(&c.sha256) {
            bail!("chunk {} checksum mismatch", c.index);
        }
    }
    let reader = BufReader::new(Chained {
        files: paths.into_iter(),
        cur: None,
    });

    let dest = PathBuf::from(&m.destination);
    let is_tar = m.mode == "tar";
    let target = if m.version == 2 && m.copy_semantics == "cp-v1" {
        place_v1(
            &m.destination,
            &dest,
            m.source_type == "directory",
            m.copy_contents,
            &m.source_name,
        )
        .map_err(|e| anyhow::anyhow!(e.message))?
    } else {
        dest
    };
    let own = (nix::unistd::Uid::current().is_root())
        .then(|| (uid.unwrap_or(0), gid.unwrap_or(uid.unwrap_or(0))));
    let perms = (!m.permissions.is_empty())
        .then(|| u32::from_str_radix(&m.permissions, 8))
        .transpose()?;
    if is_tar {
        extract_tar(reader, &target, own, perms, &globset::GlobSet::empty())?;
    } else {
        if let Some(parent) = target.parent() {
            create_parents(parent, own)?;
        }
        let tmp = session.join("assembled");
        std::io::copy(&mut { reader }, &mut File::create(&tmp)?)?;
        std::fs::set_permissions(
            &tmp,
            std::fs::Permissions::from_mode(perms.unwrap_or(0o644)),
        )?;
        if let Some((u, g)) = own {
            std::os::unix::fs::chown(&tmp, Some(u), Some(g))?;
        }
        if std::fs::rename(&tmp, &target).is_err() {
            // Different filesystem: copy instead.
            std::fs::copy(&tmp, &target)?;
        }
    }
    std::fs::remove_dir_all(&session)?;
    Ok(())
}

/// Reads a sequence of files as one stream.
struct Chained {
    files: std::vec::IntoIter<PathBuf>,
    cur: Option<File>,
}

impl Read for Chained {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        loop {
            if self.cur.is_none() {
                match self.files.next() {
                    Some(p) => self.cur = Some(File::open(p)?),
                    None => return Ok(0),
                }
            }
            let n = self.cur.as_mut().unwrap().read(buf)?;
            if n > 0 {
                return Ok(n);
            }
            self.cur = None;
        }
    }
}
