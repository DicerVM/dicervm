//! `/v1/cp`: file and directory transfer (legacy `binary`/`tar` and `cp-v1-*`).

use crate::{
    error::{ApiError, ApiResult},
    exec::url_pairs,
    fs::{chown_default, mode_string},
    user,
};
use axum::{
    Json,
    body::Body,
    extract::RawQuery,
    http::{HeaderValue, header},
    response::Response,
};
use dicer_types::{
    cp::{self, CpMode},
    exec::parse_bool,
};
use futures::TryStreamExt;
use std::{
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
};
use tokio_util::io::{ReaderStream, StreamReader, SyncIoBridge};

#[derive(Default)]
struct CpQuery {
    path: String,
    mode: String,
    v1: bool,
    uid: Option<u32>,
    gid: Option<u32>,
    permissions: Option<u32>,
    excludes: Vec<String>,
    source_name: String,
    source_type: String,
    copy_contents: bool,
}

fn parse(raw: Option<String>) -> ApiResult<(CpQuery, CpMode)> {
    let mut q = CpQuery::default();
    for (k, v) in url_pairs(&raw.unwrap_or_default()) {
        match k.as_str() {
            "path" => q.path = v,
            "mode" => q.mode = v,
            "copy_semantics" => q.v1 = v == cp::SEMANTICS_V1,
            "uid" if !v.is_empty() => {
                q.uid = Some(
                    v.parse()
                        .map_err(|_| ApiError::bad_request("invalid uid"))?,
                )
            }
            "gid" if !v.is_empty() => {
                q.gid = Some(
                    v.parse()
                        .map_err(|_| ApiError::bad_request("invalid gid"))?,
                )
            }
            "permissions" if !v.is_empty() => {
                q.permissions = Some(
                    u32::from_str_radix(&v, 8)
                        .map_err(|_| ApiError::bad_request("invalid permissions"))?,
                )
            }
            "exclude" if !v.is_empty() => q.excludes.push(v),
            "source_name" => q.source_name = v,
            "source_type" => q.source_type = v,
            "copy_contents" => q.copy_contents = parse_bool(&v),
            _ => {}
        }
    }
    if q.path.is_empty() {
        return Err(ApiError::bad_request("path is required"));
    }
    let mode = CpMode::parse(&q.mode)
        .ok_or_else(|| ApiError::bad_request(format!("invalid mode: {}", q.mode)))?;
    Ok((q, mode))
}

fn excludes(patterns: &[String]) -> ApiResult<globset::GlobSet> {
    let mut b = globset::GlobSetBuilder::new();
    for p in patterns {
        b.add(
            globset::Glob::new(p)
                .map_err(|e| ApiError::bad_request(format!("invalid exclude {p:?}: {e}")))?,
        );
    }
    b.build().map_err(|e| ApiError::bad_request(e.to_string()))
}

/// Resolve the owner for written files: explicit uid/gid, else the default user.
fn owner(q: &CpQuery) -> Option<(u32, u32)> {
    if !nix::unistd::Uid::current().is_root() {
        return None;
    }
    let who = user::resolve(q.uid, q.gid);
    Some((who.uid, who.gid))
}

// ---------------------------------------------------------------- download

/// `GET /v1/cp`.
pub async fn download(RawQuery(raw): RawQuery) -> ApiResult<Response> {
    let (q, mode) = parse(raw)?;
    let path = user::expand_tilde(&q.path, &user::resolve(q.uid, None).home);
    let meta = tokio::fs::metadata(&path)
        .await
        .map_err(|e| ApiError::io(e, &path))?;
    let is_dir = meta.is_dir();
    let excl = excludes(&q.excludes)?;

    let as_tar = match mode {
        CpMode::Binary | CpMode::V1Binary if is_dir => {
            return Err(ApiError::bad_request("must specify a file not a directory"));
        }
        CpMode::V1Tar if !is_dir => {
            return Err(ApiError::bad_request(
                "cp-v1-tar requires a directory source",
            ));
        }
        CpMode::Binary | CpMode::V1Binary => false,
        CpMode::Tar | CpMode::V1Tar => true,
        CpMode::V1Recursive => is_dir,
    };

    let mut resp = if as_tar {
        let (reader, writer) = tokio::io::duplex(256 * 1024);
        let root = path.clone();
        tokio::task::spawn_blocking(move || {
            let w = SyncIoBridge::new(writer);
            if let Err(e) = write_tar(w, &root, is_dir, &excl) {
                tracing::warn!("tar of {} failed: {e:#}", root.display());
            }
        });
        let mut r = Response::new(Body::from_stream(ReaderStream::new(reader)));
        r.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/x-tar"),
        );
        r
    } else {
        let f = tokio::fs::File::open(&path)
            .await
            .map_err(|e| ApiError::io(e, &path))?;
        let mut r = Response::new(Body::from_stream(ReaderStream::new(f)));
        let h = r.headers_mut();
        h.insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/octet-stream"),
        );
        h.insert(header::CONTENT_LENGTH, HeaderValue::from(meta.len()));
        r
    };
    let h = resp.headers_mut();
    h.insert(
        cp::HEADER_FILE_MODE,
        HeaderValue::from_str(&mode_string(meta.permissions().mode())).unwrap(),
    );
    if mode.is_v1() || q.v1 {
        h.insert(
            cp::HEADER_SOURCE_TYPE,
            HeaderValue::from_static(if is_dir { "directory" } else { "file" }),
        );
        if !(q.path == "/" || q.path.ends_with("/.")) {
            let name = path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default();
            if !name.is_empty() {
                h.insert(
                    cp::HEADER_SOURCE_NAME_B64,
                    HeaderValue::from_str(&cp::encode_source_name(&name)).unwrap(),
                );
            }
        }
    }
    Ok(resp)
}

/// Write a ustar archive. For a directory the entries are its *contents*
/// (`a.txt`, `sub/b.txt`); for a file, one entry named after the file.
fn write_tar(
    w: impl Write,
    root: &Path,
    is_dir: bool,
    excl: &globset::GlobSet,
) -> anyhow::Result<()> {
    let mut b = tar::Builder::new(w);
    b.follow_symlinks(false);
    b.mode(tar::HeaderMode::Complete);
    if !is_dir {
        let name = root
            .file_name()
            .ok_or_else(|| anyhow::anyhow!("no file name"))?;
        b.append_path_with_name(root, name)?;
        b.finish()?;
        return Ok(());
    }
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let dir = root.join(&rel);
        let mut entries: Vec<_> = std::fs::read_dir(&dir)?.flatten().collect();
        entries.sort_by_key(|e| e.file_name());
        for e in entries {
            let rel_child = rel.join(e.file_name());
            if excl.is_match(&rel_child) || excl.is_match(e.file_name()) {
                continue;
            }
            let ft = e.file_type()?;
            if ft.is_dir() {
                b.append_dir(&rel_child, e.path())?;
                stack.push(rel_child);
            } else if ft.is_file() || ft.is_symlink() {
                b.append_path_with_name(e.path(), &rel_child)?;
            }
        }
    }
    b.finish()?;
    Ok(())
}

// ---------------------------------------------------------------- upload

/// `POST /v1/cp`.
pub async fn upload(RawQuery(raw): RawQuery, body: Body) -> ApiResult<Json<serde_json::Value>> {
    let (q, mode) = parse(raw)?;
    let home = user::resolve(q.uid, None).home;
    let dest = user::expand_tilde(&q.path, &home);
    let is_tar = match mode {
        CpMode::Binary | CpMode::V1Binary => false,
        CpMode::Tar | CpMode::V1Tar => true,
        CpMode::V1Recursive => q.source_type == "directory",
    };
    let target = if mode.is_v1() || q.v1 {
        place_v1(&q.path, &dest, is_tar, q.copy_contents, &q.source_name)?
    } else {
        dest
    };
    let own = owner(&q);
    let reader = StreamReader::new(body.into_data_stream().map_err(std::io::Error::other));

    if is_tar {
        let excl = excludes(&q.excludes)?;
        let t = target.clone();
        let perms = q.permissions;
        let r = SyncIoBridge::new(reader);
        tokio::task::spawn_blocking(move || extract_tar(r, &t, own, perms, &excl))
            .await
            .map_err(|e| ApiError::internal(e.to_string()))?
            .map_err(|e| {
                ApiError::bad_request(format!("extract into {}: {e:#}", target.display()))
            })?;
    } else {
        write_file(reader, &target, q.permissions.unwrap_or(0o644), own).await?;
    }
    Ok(Json(serde_json::json!({ "path": target })))
}

/// cp-v1 placement: into `dest/source_name` when `dest` is an existing directory,
/// ends in `/`, or is `~`; `copy_contents` merges a directory into `dest`;
/// otherwise exactly `dest`.
pub fn place_v1(
    raw_path: &str,
    dest: &Path,
    is_dir_source: bool,
    copy_contents: bool,
    source_name: &str,
) -> ApiResult<PathBuf> {
    let dest_meta = std::fs::metadata(dest).ok();
    let dest_is_dir = dest_meta.as_ref().is_some_and(|m| m.is_dir());
    if is_dir_source && dest_meta.as_ref().is_some_and(|m| !m.is_dir()) {
        return Err(ApiError::bad_request(format!(
            "cannot copy a directory onto file {}",
            dest.display()
        )));
    }
    if is_dir_source && copy_contents {
        return Ok(dest.to_path_buf());
    }
    if dest_is_dir || raw_path.ends_with('/') || raw_path == "~" {
        if source_name.is_empty()
            || source_name.contains('/')
            || source_name == ".."
            || source_name == "."
        {
            return Err(ApiError::bad_request(
                "source_name is required to copy into a directory",
            ));
        }
        return Ok(dest.join(source_name));
    }
    Ok(dest.to_path_buf())
}

async fn write_file(
    mut reader: impl tokio::io::AsyncRead + Unpin,
    target: &Path,
    perms: u32,
    own: Option<(u32, u32)>,
) -> ApiResult<()> {
    if tokio::fs::metadata(target).await.is_ok_and(|m| m.is_dir()) {
        return Err(ApiError::bad_request(format!(
            "{} is a directory",
            target.display()
        )));
    }
    if let Some(parent) = target.parent() {
        create_parents(parent, own).map_err(|e| ApiError::io(e, parent))?;
    }
    let tmp = target.with_file_name(format!(
        ".{}.dicer-tmp-{}",
        target
            .file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default(),
        std::process::id()
    ));
    let res = async {
        let mut f = tokio::fs::File::create(&tmp).await?;
        tokio::io::copy(&mut reader, &mut f).await?;
        f.sync_all().await?;
        tokio::fs::set_permissions(&tmp, std::fs::Permissions::from_mode(perms)).await?;
        if let Some((u, g)) = own {
            std::os::unix::fs::chown(&tmp, Some(u), Some(g))?;
        }
        tokio::fs::rename(&tmp, target).await
    }
    .await;
    if let Err(e) = res {
        let _ = tokio::fs::remove_file(&tmp).await;
        return Err(ApiError::io(e, target));
    }
    Ok(())
}

/// `mkdir -p`, chowning each directory created.
pub fn create_parents(dir: &Path, own: Option<(u32, u32)>) -> std::io::Result<()> {
    if dir.as_os_str().is_empty() || dir.is_dir() {
        return Ok(());
    }
    if let Some(p) = dir.parent() {
        create_parents(p, own)?;
    }
    match std::fs::create_dir(dir) {
        Ok(()) => {
            if let Some((u, g)) = own {
                std::os::unix::fs::chown(dir, Some(u), Some(g))?;
            } else {
                chown_default(dir);
            }
            Ok(())
        }
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Extract regular files and directories (symlinks too, kept inside `dest`).
pub fn extract_tar(
    r: impl std::io::Read,
    dest: &Path,
    own: Option<(u32, u32)>,
    perms: Option<u32>,
    excl: &globset::GlobSet,
) -> anyhow::Result<()> {
    create_parents(dest, own)?;
    let mut ar = tar::Archive::new(crate::tarfix::DirSizeFix::new(r));
    ar.set_preserve_permissions(true);
    ar.set_overwrite(true);
    for entry in ar.entries()? {
        let mut entry = entry?;
        let rel = entry.path()?.into_owned();
        if excl.is_match(&rel) {
            continue;
        }
        let kind = entry.header().entry_type();
        if !(kind.is_file() || kind.is_dir() || kind.is_symlink()) {
            continue;
        }
        let out = dest.join(&rel);
        if let Some(parent) = out.parent() {
            create_parents(parent, own)?;
        }
        // `unpack_in` refuses paths that escape `dest`.
        if !entry.unpack_in(dest)? {
            continue;
        }
        if let (Some(p), true) = (perms, kind.is_file()) {
            std::fs::set_permissions(&out, std::fs::Permissions::from_mode(p))?;
        }
        if let Some((u, g)) = own {
            std::os::unix::fs::lchown(&out, Some(u), Some(g))?;
        }
    }
    Ok(())
}
