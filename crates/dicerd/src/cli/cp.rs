//! `vm cp`: copy files and directories with cp-v1 placement semantics.

use super::client::{Client, query, seg};
use anyhow::{Context, bail};
use base64::Engine;
use bytes::Bytes;
use clap::Args;
use dicer_types::cp::{
    HEADER_FILE_MODE, HEADER_SOURCE_NAME_B64, HEADER_SOURCE_TYPE, HEADER_UNPACKED_SIZE,
    SEMANTICS_V1,
};
use futures::StreamExt;
use globset::{GlobBuilder, GlobSet, GlobSetBuilder};
use reqwest::Method;
use std::{
    io::Write,
    os::unix::fs::{OpenOptionsExt, PermissionsExt},
    path::{Path, PathBuf},
};

#[derive(Args)]
pub struct CpArgs {
    /// Source: a local path or HOST:path.
    pub src: String,
    /// Destination: a local path or HOST:path.
    pub dst: String,
    /// Copy directories (tar mode).
    #[arg(long, short = 'r')]
    pub recursive: bool,
    /// Transfer mode: `binary` (one file) or `tar` (a directory).
    #[arg(long, value_parser = ["binary", "tar"])]
    pub mode: Option<String>,
    /// Owner uid of files written in the VM.
    #[arg(long)]
    pub uid: Option<u32>,
    /// Owner gid of files written in the VM.
    #[arg(long)]
    pub gid: Option<u32>,
    /// Octal permissions of the written file, e.g. 0755.
    #[arg(long)]
    pub permissions: Option<String>,
    /// Glob of paths to skip in directory copies (repeatable).
    #[arg(long)]
    pub exclude: Vec<String>,
}

/// Split `HOST:path`. A colon after a `/` belongs to a local path.
fn remote(spec: &str) -> Option<(&str, &str)> {
    let (h, p) = spec.split_once(':')?;
    if h.is_empty() || h.contains('/') {
        return None;
    }
    Some((h, p))
}

fn copy_contents_suffix(p: &str) -> bool {
    p.trim_end_matches('/').ends_with("/.")
}

pub async fn run(c: &Client, a: &CpArgs) -> anyhow::Result<i32> {
    if let Some(p) = &a.permissions {
        u32::from_str_radix(p, 8).with_context(|| format!("invalid permissions {p:?}"))?;
    }
    match (remote(&a.src), remote(&a.dst)) {
        (None, Some((h, p))) => {
            let host = c.resolve(h).await?;
            upload(c, a, &host, &a.src, p).await?;
        }
        (Some((h, p)), None) => {
            let host = c.resolve(h).await?;
            download(c, a, &host, p, &a.dst).await?;
        }
        (Some(_), Some(_)) => bail!("copying between two VMs is not supported"),
        (None, None) => bail!("one of source or destination must be HOST:path"),
    }
    Ok(0)
}

/// Exclusion globs: matched against the relative path, and patterns without
/// a `/` also against the basename.
struct Excludes {
    full: GlobSet,
    base: GlobSet,
}

impl Excludes {
    fn new(patterns: &[String]) -> anyhow::Result<Self> {
        let mut full = GlobSetBuilder::new();
        let mut base = GlobSetBuilder::new();
        for p in patterns {
            let p = p.trim().trim_start_matches("./").trim_end_matches('/');
            if p.is_empty() {
                continue;
            }
            let g = GlobBuilder::new(p).literal_separator(true).build()?;
            if !p.contains('/') {
                base.add(g.clone());
            }
            full.add(g);
        }
        Ok(Self {
            full: full.build()?,
            base: base.build()?,
        })
    }

    fn matches(&self, rel: &str) -> bool {
        let name = rel.rsplit('/').next().unwrap_or(rel);
        self.full.is_match(rel) || self.base.is_match(name)
    }
}

/// Regular files and directories under `root`, relative, in walk order.
pub(super) fn walk(
    root: &Path,
    patterns: &[String],
) -> anyhow::Result<Vec<(String, std::fs::Metadata)>> {
    let set = Excludes::new(patterns)?;
    let mut out = vec![];
    let mut stack = vec![(root.to_path_buf(), String::new())];
    while let Some((dir, rel)) = stack.pop() {
        let mut entries: Vec<_> = std::fs::read_dir(&dir)
            .with_context(|| format!("read {}", dir.display()))?
            .collect::<Result<_, _>>()?;
        entries.sort_by_key(|e| e.file_name());
        for e in entries.into_iter().rev() {
            let name = e.file_name().to_string_lossy().to_string();
            let r = if rel.is_empty() {
                name
            } else {
                format!("{rel}/{name}")
            };
            if set.matches(&r) {
                continue;
            }
            let md = std::fs::symlink_metadata(e.path())?;
            if md.is_dir() {
                stack.push((e.path(), r.clone()));
                out.push((r, md));
            } else if md.is_file() {
                out.push((r, md));
            }
        }
    }
    out.sort_by(|a, b| a.0.cmp(&b.0));
    Ok(out)
}

/// `std::io::Write` that feeds an HTTP body stream.
struct ChannelWriter {
    tx: tokio::sync::mpsc::Sender<std::io::Result<Bytes>>,
    buf: Vec<u8>,
}

impl ChannelWriter {
    fn send(&mut self) -> std::io::Result<()> {
        if self.buf.is_empty() {
            return Ok(());
        }
        let chunk = Bytes::from(std::mem::take(&mut self.buf));
        self.tx
            .blocking_send(Ok(chunk))
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::BrokenPipe, "upload aborted"))
    }
}

impl Write for ChannelWriter {
    fn write(&mut self, data: &[u8]) -> std::io::Result<usize> {
        self.buf.extend_from_slice(data);
        if self.buf.len() >= 256 * 1024 {
            self.send()?;
        }
        Ok(data.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.send()
    }
}

/// One tar entry: its name in the archive, the local path it is read from,
/// and that path's `symlink_metadata`.
pub(super) type TarEntry = (String, PathBuf, std::fs::Metadata);

/// Stream regular files, directories and symlinks as a ustar archive.
pub(super) fn tar_body(entries: Vec<TarEntry>) -> reqwest::Body {
    let (tx, rx) = tokio::sync::mpsc::channel::<std::io::Result<Bytes>>(8);
    tokio::task::spawn_blocking(move || {
        let w = ChannelWriter {
            tx: tx.clone(),
            buf: Vec::new(),
        };
        let res = (|| -> std::io::Result<()> {
            let mut b = tar::Builder::new(w);
            for (rel, src, md) in &entries {
                let mut h = tar::Header::new_ustar();
                let mode = md.permissions().mode() & 0o7777;
                h.set_mode(mode);
                h.set_mtime(
                    md.modified()
                        .ok()
                        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                        .map(|d| d.as_secs())
                        .unwrap_or(0),
                );
                if md.is_dir() {
                    h.set_entry_type(tar::EntryType::Directory);
                    h.set_size(0);
                    b.append_data(&mut h, format!("{rel}/"), std::io::empty())?;
                } else if md.is_symlink() {
                    h.set_entry_type(tar::EntryType::Symlink);
                    h.set_size(0);
                    b.append_link(&mut h, rel, std::fs::read_link(src)?)?;
                } else {
                    h.set_entry_type(tar::EntryType::Regular);
                    h.set_size(md.len());
                    let f = std::fs::File::open(src)?;
                    b.append_data(&mut h, rel, f)?;
                }
            }
            let mut w = b.into_inner()?;
            w.flush()
        })();
        if let Err(e) = res {
            let _ = tx.blocking_send(Err(e));
        }
    });
    reqwest::Body::wrap_stream(tokio_stream::wrappers::ReceiverStream::new(rx))
}

/// Upload `entries` as one tar and merge them into the directory `dest` in
/// the VM (created if missing), owned by the guest's default user.
pub(super) async fn upload_entries(
    c: &Client,
    host: &str,
    dest: &str,
    entries: Vec<TarEntry>,
) -> anyhow::Result<()> {
    let name = base_name(dest);
    let q: Vec<(&str, &str)> = vec![
        ("path", dest),
        ("mode", "cp-v1-tar"),
        ("copy_semantics", SEMANTICS_V1),
        ("source_name", &name),
        ("source_type", "directory"),
        ("copy_contents", "true"),
    ];
    let size: u64 = entries
        .iter()
        .filter(|(_, _, m)| m.is_file())
        .map(|(_, _, m)| m.len())
        .sum();
    let rb = c
        .request(Method::POST, &format!("/vm/{}/cp{}", seg(host), query(q)))
        .header("content-type", "application/x-tar")
        .header(HEADER_UNPACKED_SIZE, size.to_string())
        .body(tar_body(entries));
    c.send(rb).await.context("copy to VM")?;
    Ok(())
}

/// Write `data` to the file `dest` in the VM, owned by the default user.
pub(super) async fn write_file(
    c: &Client,
    host: &str,
    dest: &str,
    data: Vec<u8>,
) -> anyhow::Result<()> {
    let name = base_name(dest);
    let q: Vec<(&str, &str)> = vec![
        ("path", dest),
        ("mode", "cp-v1-binary"),
        ("copy_semantics", SEMANTICS_V1),
        ("source_name", &name),
        ("source_type", "file"),
    ];
    let rb = c
        .request(Method::POST, &format!("/vm/{}/cp{}", seg(host), query(q)))
        .header("content-type", "application/octet-stream")
        .header("content-length", data.len().to_string())
        .body(data);
    c.send(rb)
        .await
        .with_context(|| format!("write {dest} in the VM"))?;
    Ok(())
}

/// Download the file `src` in the VM to the local file `dest`.
pub(super) async fn read_file(
    c: &Client,
    host: &str,
    src: &str,
    dest: &Path,
) -> anyhow::Result<()> {
    let q: Vec<(&str, &str)> = vec![
        ("path", src),
        ("mode", "cp-v1-binary"),
        ("copy_semantics", SEMANTICS_V1),
    ];
    let res = c
        .send(c.request(Method::GET, &format!("/vm/{}/cp{}", seg(host), query(q))))
        .await
        .with_context(|| format!("copy {src} from the VM"))?;
    let mut f =
        std::fs::File::create(dest).with_context(|| format!("create {}", dest.display()))?;
    let mut stream = res.bytes_stream();
    while let Some(chunk) = stream.next().await {
        f.write_all(&chunk?)?;
    }
    Ok(())
}

fn base_name(p: &str) -> String {
    Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "data".into())
}

pub(super) async fn upload(
    c: &Client,
    a: &CpArgs,
    host: &str,
    local: &str,
    dest: &str,
) -> anyhow::Result<()> {
    let abs = std::path::absolute(local).with_context(|| format!("resolve {local}"))?;
    let md = std::fs::metadata(&abs).with_context(|| format!("source {local}"))?;
    let mode = match a.mode.as_deref() {
        Some(m) => m,
        None if md.is_dir() => "tar",
        None => "binary",
    };
    if mode == "binary" && !md.is_file() {
        bail!("binary source must be a regular file: {local} (use -r for directories)");
    }
    if mode == "tar" && !md.is_dir() {
        bail!("tar source must be a directory: {local}");
    }
    if md.is_dir() && !a.recursive && a.mode.is_none() {
        tracing::info!("{local} is a directory; copying recursively");
    }
    // Clean the path so `dir/.` names `dir`, then take its basename.
    let clean: PathBuf = abs.components().collect();
    let copy_contents = copy_contents_suffix(local) || clean.parent().is_none();
    let name = clean
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    if name.is_empty() && !copy_contents {
        bail!("source must have a named path: {local}");
    }
    let uid = a.uid.map(|u| u.to_string());
    let gid = a.gid.map(|g| g.to_string());
    let wire = if mode == "tar" {
        "cp-v1-tar"
    } else {
        "cp-v1-binary"
    };
    let source_type = if mode == "tar" { "directory" } else { "file" };
    let mut q: Vec<(&str, &str)> = vec![
        ("path", dest),
        ("mode", wire),
        ("copy_semantics", SEMANTICS_V1),
        ("source_name", &name),
        ("source_type", source_type),
    ];
    if copy_contents && mode == "tar" {
        q.push(("copy_contents", "true"));
    }
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    if let Some(g) = &gid {
        q.push(("gid", g));
    }
    if let Some(p) = &a.permissions {
        q.push(("permissions", p));
    }
    if mode == "tar" {
        q.extend(a.exclude.iter().map(|e| ("exclude", e.as_str())));
    }
    let rb = c.request(Method::POST, &format!("/vm/{}/cp{}", seg(host), query(q)));
    let rb = if mode == "tar" {
        let entries = walk(&clean, &a.exclude)?;
        let size: u64 = entries
            .iter()
            .filter(|(_, m)| m.is_file())
            .map(|(_, m)| m.len())
            .sum();
        rb.header("content-type", "application/x-tar")
            .header(HEADER_UNPACKED_SIZE, size.to_string())
            .body(tar_body(
                entries
                    .into_iter()
                    .map(|(rel, md)| {
                        let src = clean.join(&rel);
                        (rel, src, md)
                    })
                    .collect(),
            ))
    } else {
        let f = tokio::fs::File::open(&clean).await?;
        rb.header("content-type", "application/octet-stream")
            .header("content-length", md.len().to_string())
            .body(reqwest::Body::wrap_stream(
                tokio_util::io::ReaderStream::new(f),
            ))
    };
    c.send(rb).await.context("copy to VM")?;
    Ok(())
}

fn valid_name(n: &str) -> bool {
    !n.is_empty() && n != "." && n != ".." && !n.contains('/') && !n.contains('\\')
}

async fn download(
    c: &Client,
    a: &CpArgs,
    host: &str,
    src: &str,
    local: &str,
) -> anyhow::Result<()> {
    let wire = match a.mode.as_deref() {
        Some("binary") => "cp-v1-binary",
        Some(_) => "cp-v1-tar",
        // Without an explicit mode, accept a file or a directory.
        None => "cp-v1-recursive",
    };
    let mut q: Vec<(&str, &str)> = vec![
        ("path", src),
        ("mode", wire),
        ("copy_semantics", SEMANTICS_V1),
    ];
    q.extend(a.exclude.iter().map(|e| ("exclude", e.as_str())));
    let res = c
        .send(c.request(Method::GET, &format!("/vm/{}/cp{}", seg(host), query(q))))
        .await
        .context("copy from VM")?;

    let clean_src = src.trim_end_matches('/');
    let copy_contents = copy_contents_suffix(src) || src == "/" || clean_src.is_empty();
    let header = |k: &str| {
        res.headers()
            .get(k)
            .and_then(|v| v.to_str().ok())
            .map(|s| s.trim().to_string())
            .unwrap_or_default()
    };
    let kind = header(HEADER_SOURCE_TYPE);
    let name = match header(HEADER_SOURCE_NAME_B64) {
        n if n.is_empty() => String::new(),
        n => String::from_utf8(
            base64::engine::general_purpose::URL_SAFE_NO_PAD
                .decode(n)
                .context("invalid source name from server")?,
        )?,
    };
    let file_mode = header(HEADER_FILE_MODE);
    if kind.is_empty() {
        bail!("the server did not send cp-v1 copy metadata");
    }
    if !copy_contents && !valid_name(&name) {
        bail!("invalid source name from server: {name:?}");
    }
    match kind.as_str() {
        "file" => {
            if a.mode.as_deref() == Some("tar") {
                bail!("{src} is a file; use --mode binary or omit --mode");
            }
            let dest = local_file_destination(local, &name)?;
            let mode = match (&a.permissions, file_mode.as_str()) {
                (Some(p), _) => u32::from_str_radix(p, 8)?,
                (None, "") => 0o600,
                (None, m) => u32::from_str_radix(m, 8).unwrap_or(0o600),
            };
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .mode(mode)
                .open(&dest)
                .with_context(|| format!("create {}", dest.display()))?;
            let mut stream = res.bytes_stream();
            while let Some(chunk) = stream.next().await {
                f.write_all(&chunk?)?;
            }
            Ok(())
        }
        "directory" => {
            if a.mode.as_deref() == Some("binary") {
                bail!("{src} is a directory; use -r");
            }
            let dest = local_dir_destination(local, &name, copy_contents)?;
            let stream = res.bytes_stream().map(|r| r.map_err(std::io::Error::other));
            let reader = tokio_util::io::StreamReader::new(stream);
            let bridge = tokio_util::io::SyncIoBridge::new(reader);
            tokio::task::spawn_blocking(move || extract(bridge, &dest)).await??;
            Ok(())
        }
        k => bail!("unexpected source type from server: {k:?}"),
    }
}

fn extract(r: impl std::io::Read, dest: &Path) -> anyhow::Result<()> {
    let mut ar = tar::Archive::new(r);
    ar.set_preserve_mtime(true);
    for entry in ar.entries()? {
        let mut entry = entry?;
        match entry.header().entry_type() {
            tar::EntryType::Regular | tar::EntryType::Directory => {
                entry.unpack_in(dest)?;
            }
            _ => {}
        }
    }
    Ok(())
}

/// Where a downloaded file goes: into `local` if it is a directory (or ends
/// in `/`), otherwise at `local` itself.
fn local_file_destination(local: &str, name: &str) -> anyhow::Result<PathBuf> {
    let p = Path::new(local);
    match std::fs::metadata(p) {
        Ok(m) if m.is_dir() => Ok(p.join(name)),
        Ok(_) => Ok(p.to_path_buf()),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.into()),
        Err(_) if local.ends_with('/') => {
            std::fs::create_dir_all(p)?;
            Ok(p.join(name))
        }
        Err(_) => Ok(p.to_path_buf()),
    }
}

/// Where a downloaded directory goes: `local/name` if `local` exists,
/// `local` itself if it does not (or when copying contents).
fn local_dir_destination(local: &str, name: &str, contents: bool) -> anyhow::Result<PathBuf> {
    let p = Path::new(local);
    let dest = match std::fs::metadata(p) {
        Ok(m) if !m.is_dir() => bail!("destination exists and is not a directory: {local}"),
        Ok(_) if contents => p.to_path_buf(),
        Ok(_) => p.join(name),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
        Err(_) => p.to_path_buf(),
    };
    std::fs::create_dir_all(&dest)?;
    Ok(dest)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_specs() {
        assert_eq!(remote("vm-1:/tmp/x"), Some(("vm-1", "/tmp/x")));
        assert_eq!(remote("dev:~/notes.txt"), Some(("dev", "~/notes.txt")));
        assert_eq!(remote("./a:b"), None);
        assert_eq!(remote("/tmp/x"), None);
        assert_eq!(remote(":x"), None);
    }

    #[test]
    fn walk_excludes() {
        let d = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(d.path().join("src/.git")).unwrap();
        std::fs::write(d.path().join("src/a.rs"), "a").unwrap();
        std::fs::write(d.path().join("src/b.log"), "b").unwrap();
        std::fs::write(d.path().join("src/.git/HEAD"), "h").unwrap();
        let names: Vec<String> = walk(d.path(), &["*.log".into(), "**/.git/**".into()])
            .unwrap()
            .into_iter()
            .map(|(n, _)| n)
            .collect();
        assert_eq!(names, ["src", "src/.git", "src/a.rs"]);
    }
}
