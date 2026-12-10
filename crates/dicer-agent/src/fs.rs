//! `fs/readdir`, `fs/stat`, `fs/mkdir`, `fs/remove` and `fs/watch` (SSE).

use crate::{
    error::{ApiError, ApiResult},
    exec::url_pairs,
    user,
};
use axum::{
    Json,
    body::Body,
    extract::RawQuery,
    http::{HeaderMap, header},
    response::Response,
};
use chrono::{DateTime, Utc};
use dicer_types::{
    exec::parse_bool,
    fs::{FsInfo, MkdirRequest, WatchEvent},
    parse_go_duration,
};
use std::{
    os::unix::fs::{MetadataExt, PermissionsExt},
    path::{Path, PathBuf},
    time::Duration,
};

/// Resolve a request path; `~` expands to the home of `uid` (default user if absent).
pub fn resolve_path(path: &str, uid: Option<u32>) -> ApiResult<PathBuf> {
    if path.is_empty() {
        return Err(ApiError::bad_request("path is required"));
    }
    let who = user::resolve(uid, None);
    Ok(user::expand_tilde(path, &who.home))
}

pub fn mode_string(mode: u32) -> String {
    format!("{:04o}", mode & 0o7777)
}

pub fn info_for(path: &Path, name: String) -> std::io::Result<FsInfo> {
    let meta = std::fs::symlink_metadata(path)?;
    let ft = meta.file_type();
    let kind = if ft.is_symlink() {
        "symlink"
    } else if ft.is_dir() {
        "directory"
    } else {
        "file"
    };
    let mtime =
        DateTime::<Utc>::from_timestamp(meta.mtime(), meta.mtime_nsec() as u32).unwrap_or_default();
    Ok(FsInfo {
        name,
        kind: kind.into(),
        size: meta.len() as i64,
        mtime,
        mode: mode_string(meta.permissions().mode()),
    })
}

fn base_name(p: &Path) -> String {
    p.file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_else(|| "/".into())
}

struct PathQuery {
    path: String,
    uid: Option<u32>,
    recursive: bool,
}

fn path_query(raw: Option<String>) -> ApiResult<PathQuery> {
    let mut q = PathQuery {
        path: String::new(),
        uid: None,
        recursive: false,
    };
    for (k, v) in url_pairs(&raw.unwrap_or_default()) {
        match k.as_str() {
            "path" => q.path = v,
            "uid" if !v.is_empty() => {
                q.uid = Some(
                    v.parse()
                        .map_err(|_| ApiError::bad_request("invalid uid"))?,
                )
            }
            "recursive" => q.recursive = parse_bool(&v),
            _ => {}
        }
    }
    Ok(q)
}

/// `GET /v1/fs/stat?path=`
pub async fn stat(RawQuery(raw): RawQuery) -> ApiResult<Json<FsInfo>> {
    let q = path_query(raw)?;
    let path = resolve_path(&q.path, q.uid)?;
    let info = info_for(&path, base_name(&path)).map_err(|e| ApiError::io(e, &path))?;
    Ok(Json(info))
}

/// `GET /v1/fs/readdir?path=`
pub async fn readdir(RawQuery(raw): RawQuery) -> ApiResult<Json<Vec<FsInfo>>> {
    let q = path_query(raw)?;
    let path = resolve_path(&q.path, q.uid)?;
    let rd = std::fs::read_dir(&path).map_err(|e| ApiError::io(e, &path))?;
    let mut out = Vec::new();
    for entry in rd.flatten() {
        if let Ok(info) = info_for(
            &entry.path(),
            entry.file_name().to_string_lossy().into_owned(),
        ) {
            out.push(info);
        }
    }
    out.sort_by(|a, b| a.name.cmp(&b.name));
    Ok(Json(out))
}

/// `POST /v1/fs/mkdir` body `{path, recursive, mode}`
pub async fn mkdir(Json(req): Json<MkdirRequest>) -> ApiResult<Json<serde_json::Value>> {
    let path = resolve_path(&req.path, None)?;
    let mode = if req.mode.is_empty() {
        0o755
    } else {
        u32::from_str_radix(req.mode.trim_start_matches("0o"), 8)
            .map_err(|_| ApiError::bad_request("invalid mode"))?
    };
    let mut b = std::fs::DirBuilder::new();
    b.recursive(req.recursive);
    std::os::unix::fs::DirBuilderExt::mode(&mut b, mode);
    b.create(&path).map_err(|e| ApiError::io(e, &path))?;
    chown_default(&path);
    Ok(Json(serde_json::json!({ "path": path })))
}

/// New paths created on behalf of the default user should belong to them.
pub fn chown_default(path: &Path) {
    if nix::unistd::Uid::current().is_root() {
        let who = user::default_user();
        let _ = std::os::unix::fs::lchown(path, Some(who.uid), Some(who.gid));
    }
}

/// `DELETE /v1/fs/remove?path=&recursive=`
pub async fn remove(RawQuery(raw): RawQuery) -> ApiResult<Json<serde_json::Value>> {
    let q = path_query(raw)?;
    let path = resolve_path(&q.path, q.uid)?;
    if path == Path::new("/") {
        return Err(ApiError::bad_request("refusing to remove /"));
    }
    let meta = std::fs::symlink_metadata(&path).map_err(|e| ApiError::io(e, &path))?;
    let res = if meta.is_dir() {
        if q.recursive {
            std::fs::remove_dir_all(&path)
        } else {
            std::fs::remove_dir(&path)
        }
    } else {
        std::fs::remove_file(&path)
    };
    res.map_err(|e| ApiError::io(e, &path))?;
    Ok(Json(serde_json::json!({ "path": path, "removed": true })))
}

// ---------------------------------------------------------------- watch

struct WatchQuery {
    paths: Vec<PathBuf>,
    patterns: globset::GlobSet,
    has_patterns: bool,
    events: Vec<String>,
    recursive: bool,
    one_shot: bool,
    debounce: Duration,
    timeout: Option<Duration>,
    max_events: Option<u64>,
}

fn watch_query(raw: Option<String>) -> ApiResult<WatchQuery> {
    let mut paths = Vec::new();
    let mut globs = globset::GlobSetBuilder::new();
    let mut has_patterns = false;
    let mut events = Vec::new();
    let mut uid = None;
    let mut recursive = false;
    let mut one_shot = false;
    let mut debounce = Duration::from_millis(200);
    let mut timeout = None;
    let mut max_events = None;
    let bad = |m: &str| ApiError::bad_request(m.to_string());
    let pairs = url_pairs(&raw.unwrap_or_default());
    for (k, v) in &pairs {
        if k == "uid" && !v.is_empty() {
            uid = Some(v.parse().map_err(|_| bad("invalid uid"))?);
        }
    }
    for (k, v) in pairs {
        match k.as_str() {
            "paths" | "path" => paths.push(resolve_path(&v, uid)?),
            "patterns" | "pattern" => {
                globs.add(globset::Glob::new(&v).map_err(|e| bad(&e.to_string()))?);
                has_patterns = true;
            }
            "events" | "event" => events.extend(
                v.split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty()),
            ),
            "recursive" => recursive = parse_bool(&v),
            "one_shot" => one_shot = parse_bool(&v),
            "debounce" if !v.is_empty() => {
                debounce = parse_go_duration(&v).map_err(|e| bad(&e.to_string()))?
            }
            "timeout" if !v.is_empty() => {
                timeout = Some(parse_go_duration(&v).map_err(|e| bad(&e.to_string()))?)
            }
            "max_events" if !v.is_empty() => {
                max_events = Some(v.parse().map_err(|_| bad("invalid max_events"))?)
            }
            _ => {}
        }
    }
    if paths.is_empty() {
        return Err(bad("at least one path is required"));
    }
    Ok(WatchQuery {
        paths,
        patterns: globs.build().map_err(|e| bad(&e.to_string()))?,
        has_patterns,
        events,
        recursive,
        one_shot,
        debounce,
        timeout,
        max_events,
    })
}

fn classify(kind: &notify::EventKind) -> Option<&'static str> {
    use notify::{
        EventKind::*,
        event::{MetadataKind, ModifyKind},
    };
    match kind {
        Create(_) => Some("create"),
        Remove(_) => Some("remove"),
        Modify(ModifyKind::Name(_)) => Some("rename"),
        Modify(ModifyKind::Metadata(
            MetadataKind::Permissions | MetadataKind::Ownership | MetadataKind::Any,
        )) => Some("chmod"),
        Modify(_) => Some("write"),
        _ => None,
    }
}

/// `GET /v1/fs/watch` → `text/event-stream`.
pub async fn watch(headers: HeaderMap, RawQuery(raw): RawQuery) -> ApiResult<Response> {
    use notify::Watcher;
    let q = watch_query(raw)?;
    let start_id: u64 = match headers.get("last-event-id").and_then(|v| v.to_str().ok()) {
        Some(s) if !s.is_empty() => s
            .parse()
            .map_err(|_| ApiError::bad_request("invalid Last-Event-ID"))?,
        _ => 0,
    };
    let (ev_tx, mut ev_rx) = tokio::sync::mpsc::unbounded_channel();
    let mut watcher = notify::recommended_watcher(move |res: notify::Result<notify::Event>| {
        if let Ok(ev) = res {
            let _ = ev_tx.send(ev);
        }
    })
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let mode = if q.recursive {
        notify::RecursiveMode::Recursive
    } else {
        notify::RecursiveMode::NonRecursive
    };
    for p in &q.paths {
        watcher.watch(p, mode).map_err(|e| match e.kind {
            notify::ErrorKind::PathNotFound => {
                ApiError::not_found(format!("{}: not found", p.display()))
            }
            _ => ApiError::internal(e.to_string()),
        })?;
    }

    let (tx, rx) = tokio::sync::mpsc::channel::<String>(64);
    tokio::spawn(async move {
        let _watcher = watcher; // keep alive for the life of the stream
        let deadline = q.timeout.map(|t| tokio::time::Instant::now() + t);
        let mut id = start_id;
        let mut sent = 0u64;
        let mut heartbeat = tokio::time::interval(Duration::from_secs(15));
        heartbeat.tick().await;
        // Debounce: last event per (path, type) wins within the window.
        let mut pending: Vec<(String, PathBuf)> = Vec::new();
        let mut flush_at: Option<tokio::time::Instant> = None;
        loop {
            let sleep_until = match (flush_at, deadline) {
                (Some(a), Some(b)) => Some(a.min(b)),
                (a, b) => a.or(b),
            };
            tokio::select! {
                ev = ev_rx.recv() => {
                    let Some(ev) = ev else { return };
                    let Some(kind) = classify(&ev.kind) else { continue };
                    if !q.events.is_empty() && !q.events.iter().any(|e| e == kind || e == "all") {
                        continue;
                    }
                    for path in ev.paths {
                        if q.has_patterns {
                            let name = path.file_name().map(PathBuf::from).unwrap_or_default();
                            if !q.patterns.is_match(&path) && !q.patterns.is_match(&name) {
                                continue;
                            }
                        }
                        pending.retain(|(k, p)| !(k == kind && *p == path));
                        pending.push((kind.to_string(), path));
                    }
                    if !pending.is_empty() && flush_at.is_none() {
                        flush_at = Some(tokio::time::Instant::now() + q.debounce);
                    }
                }
                _ = heartbeat.tick() => {
                    if tx.send(": heartbeat\n\n".into()).await.is_err() { return; }
                }
                _ = async { tokio::time::sleep_until(sleep_until.unwrap()).await }, if sleep_until.is_some() => {
                    if deadline.is_some_and(|d| tokio::time::Instant::now() >= d) && flush_at.is_none() {
                        return;
                    }
                    flush_at = None;
                    for (kind, path) in pending.drain(..) {
                        id += 1;
                        let meta = std::fs::symlink_metadata(&path).ok();
                        let ev = WatchEvent {
                            id,
                            kind,
                            path: path.to_string_lossy().into_owned(),
                            timestamp: Utc::now(),
                            size: meta.as_ref().map(|m| m.len() as i64).unwrap_or_default(),
                            is_dir: meta.as_ref().is_some_and(|m| m.is_dir()),
                            message: String::new(),
                        };
                        let data = serde_json::to_string(&ev).expect("event serialises");
                        if tx.send(format!("id: {id}\nevent: watch\ndata: {data}\n\n")).await.is_err() {
                            return;
                        }
                        sent += 1;
                        if q.one_shot || q.max_events.is_some_and(|m| sent >= m) {
                            return;
                        }
                    }
                    if deadline.is_some_and(|d| tokio::time::Instant::now() >= d) {
                        return;
                    }
                }
            }
        }
    });
    let stream = futures::StreamExt::map(
        tokio_stream::wrappers::ReceiverStream::new(rx),
        Ok::<_, std::io::Error>,
    );
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "text/event-stream")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .expect("valid response"))
}
