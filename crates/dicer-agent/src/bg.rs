//! Background execs: detached processes whose output goes into a per-exec ring
//! buffer that clients can replay (`from_id`) and follow.

use crate::{error::ApiError, exec::encode_output, process, state::AppState, user};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{Path, RawQuery, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use chrono::Utc;
use dicer_types::{
    Time,
    exec::{
        BgExecInfo, BgExecStarted, ExecFrame, ExecQuery, KillRequest, KillResponse, ReapResponse,
        Stdio, WaitExitResponse, frame_type, parse_bool,
    },
};
use nix::{sys::signal, unistd::Pid};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    sync::{
        Arc, Mutex,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};
use tokio::{io::AsyncReadExt, sync::watch};

pub const DEFAULT_RING_BYTES: u64 = 1 << 20;
pub const TOTAL_RING_BUDGET: u64 = 256 << 20;
const MAX_WAIT: Duration = Duration::from_secs(600);

#[derive(Default)]
pub struct Registry {
    execs: Mutex<HashMap<String, Arc<BgExec>>>,
    reaped: Mutex<HashSet<String>>,
    reserved: AtomicU64,
}

#[derive(Debug, Clone, Default)]
struct ExitInfo {
    code: i32,
    signal: String,
    ended_at: Option<Time>,
}

struct Chunk {
    id: u64,
    kind: &'static str,
    bytes: Vec<u8>,
}

#[derive(Default)]
struct Ring {
    chunks: VecDeque<Chunk>,
    held: u64,
    next_id: u64,
    bytes_written: u64,
    bytes_dropped: u64,
    frames_dropped: u64,
}

pub struct BgExec {
    id: String,
    pid: i64,
    command: String,
    args: Vec<String>,
    cwd: String,
    uid: u32,
    started_at: Time,
    ring_bytes: u64,
    ring: Mutex<Ring>,
    /// Bumped on every new chunk and on exit, to wake followers.
    tick: watch::Sender<u64>,
    exit: watch::Sender<Option<ExitInfo>>,
}

impl BgExec {
    fn push(&self, kind: &'static str, bytes: &[u8]) {
        let mut r = self.ring.lock().unwrap();
        r.next_id += 1;
        let id = r.next_id;
        r.bytes_written += bytes.len() as u64;
        r.held += bytes.len() as u64;
        r.chunks.push_back(Chunk {
            id,
            kind,
            bytes: bytes.to_vec(),
        });
        while r.held > self.ring_bytes && r.chunks.len() > 1 {
            let old = r.chunks.pop_front().unwrap();
            r.held -= old.bytes.len() as u64;
            r.bytes_dropped += old.bytes.len() as u64;
            r.frames_dropped += 1;
        }
        drop(r);
        self.tick.send_modify(|t| *t += 1);
    }

    fn exit_info(&self) -> Option<ExitInfo> {
        self.exit.borrow().clone()
    }

    fn info(&self) -> BgExecInfo {
        let r = self.ring.lock().unwrap();
        let exit = self.exit_info();
        BgExecInfo {
            exec_id: self.id.clone(),
            pid: self.pid,
            command: self.command.clone(),
            args: self.args.clone(),
            cwd: self.cwd.clone(),
            uid: self.uid,
            started_at: self.started_at,
            running: exit.is_none(),
            exit_code: exit.as_ref().map(|e| e.code),
            signal: exit.as_ref().map(|e| e.signal.clone()).unwrap_or_default(),
            ended_at: exit.as_ref().and_then(|e| e.ended_at),
            bytes_written: r.bytes_written as i64,
            bytes_dropped: r.bytes_dropped as i64,
            next_id: r.next_id + 1,
            ring_bytes: self.ring_bytes as i64,
        }
    }

    fn exit_frame(&self, e: &ExitInfo) -> ExecFrame {
        ExecFrame {
            timestamp: Some(Utc::now()),
            kind: frame_type::EXIT.into(),
            pid: self.pid,
            ended_at: e.ended_at,
            signal: e.signal.clone(),
            exit_code: e.code,
            ..Default::default()
        }
    }

    /// Frames with id >= `from`, plus a gap frame if part of that range was evicted.
    /// Returns the frames and the next cursor.
    fn frames_from(&self, from: u64) -> (Vec<ExecFrame>, u64) {
        let r = self.ring.lock().unwrap();
        let mut out = Vec::new();
        let oldest = r.chunks.front().map(|c| c.id).unwrap_or(r.next_id + 1);
        if from < oldest && from <= r.next_id && r.frames_dropped > 0 {
            let missing = oldest - from;
            out.push(ExecFrame {
                timestamp: Some(Utc::now()),
                kind: frame_type::GAP.into(),
                dropped_frames: missing as i64,
                dropped_bytes: r.bytes_dropped as i64,
                message: format!(
                    "frames {from}..{} were evicted from the ring buffer",
                    oldest - 1
                ),
                ..Default::default()
            });
        }
        for c in r.chunks.iter().filter(|c| c.id >= from) {
            let (data, enc) = encode_output(Stdio::Base64, &c.bytes);
            out.push(ExecFrame {
                id: c.id,
                kind: c.kind.into(),
                encoding: enc.into(),
                data,
                ..Default::default()
            });
        }
        (out, from.max(r.next_id + 1))
    }
}

impl Registry {
    fn get(&self, id: &str) -> Result<Arc<BgExec>, ApiError> {
        if let Some(e) = self.execs.lock().unwrap().get(id) {
            return Ok(e.clone());
        }
        if self.reaped.lock().unwrap().contains(id) {
            return Err(ApiError::gone(format!("exec {id} has been reaped")));
        }
        Err(ApiError::not_found(format!("exec {id} not found")))
    }

    pub fn summaries(&self) -> Vec<BgExecInfo> {
        let mut v: Vec<_> = self
            .execs
            .lock()
            .unwrap()
            .values()
            .map(|e| e.info())
            .collect();
        v.sort_by_key(|i| i.started_at);
        v
    }
}

fn new_exec_id() -> String {
    use rand::Rng;
    let bytes: [u8; 8] = rand::rng().random();
    format!(
        "ex_{}",
        bytes.iter().map(|b| format!("{b:02x}")).collect::<String>()
    )
}

/// Launch a background exec (`POST /v1/exec?background=true`).
pub async fn start(state: AppState, q: ExecQuery) -> Result<Response, ApiError> {
    let reg = &state.bg;
    let ring_bytes = q
        .ring_bytes
        .filter(|b| *b > 0)
        .unwrap_or(DEFAULT_RING_BYTES);
    let prev = reg.reserved.fetch_add(ring_bytes, Ordering::SeqCst);
    if prev + ring_bytes > TOTAL_RING_BUDGET {
        reg.reserved.fetch_sub(ring_bytes, Ordering::SeqCst);
        return Err(ApiError::new(
            StatusCode::SERVICE_UNAVAILABLE,
            "background exec ring budget exhausted",
        ));
    }
    let who = user::resolve(q.uid, q.gid);
    let mut child = match process::spawn(&q, &who, false) {
        Ok(c) => c,
        Err(e) => {
            reg.reserved.fetch_sub(ring_bytes, Ordering::SeqCst);
            return Err(ApiError::bad_request(format!(
                "failed to start {}: {e}",
                q.cmd
            )));
        }
    };
    let exec = Arc::new(BgExec {
        id: new_exec_id(),
        pid: child.id().unwrap_or_default() as i64,
        command: q.cmd.clone(),
        args: q.args.clone(),
        cwd: q.cwd.clone(),
        uid: who.uid,
        started_at: Utc::now(),
        ring_bytes,
        ring: Mutex::default(),
        tick: watch::Sender::new(0),
        exit: watch::Sender::new(None),
    });
    reg.execs
        .lock()
        .unwrap()
        .insert(exec.id.clone(), exec.clone());

    let readers: Vec<_> = [
        child.stdout.take().map(|r| {
            (
                Box::new(r) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
                frame_type::STDOUT,
            )
        }),
        child.stderr.take().map(|r| {
            (
                Box::new(r) as Box<dyn tokio::io::AsyncRead + Unpin + Send>,
                frame_type::STDERR,
            )
        }),
    ]
    .into_iter()
    .flatten()
    .map(|(mut r, kind)| {
        let exec = exec.clone();
        tokio::spawn(async move {
            let mut buf = vec![0u8; 32 * 1024];
            while let Ok(n) = r.read(&mut buf).await {
                if n == 0 {
                    break;
                }
                exec.push(kind, &buf[..n]);
            }
        })
    })
    .collect();
    let waiter = exec.clone();
    tokio::spawn(async move {
        for r in readers {
            let _ = r.await;
        }
        let (code, signal) = match child.wait().await {
            Ok(s) => process::decode_status(s),
            Err(_) => (-1, String::new()),
        };
        waiter.exit.send_replace(Some(ExitInfo {
            code,
            signal,
            ended_at: Some(Utc::now()),
        }));
        waiter.tick.send_modify(|t| *t += 1);
    });

    let body = BgExecStarted {
        exec_id: exec.id.clone(),
        pid: exec.pid,
        started_at: exec.started_at,
        ring_bytes: ring_bytes as i64,
    };
    Ok((StatusCode::CREATED, Json(body)).into_response())
}

/// `GET /v1/exec`
pub async fn list(State(state): State<AppState>) -> Json<Vec<BgExecInfo>> {
    Json(state.bg.summaries())
}

/// `GET /v1/exec/{id}`
pub async fn info(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<BgExecInfo>, ApiError> {
    Ok(Json(state.bg.get(&id)?.info()))
}

/// `GET /v1/exec/{id}/logs?follow=&from_id=`
pub async fn logs(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Response, ApiError> {
    let exec = state.bg.get(&id)?;
    let mut follow = false;
    let mut from = 1u64;
    for (k, v) in crate::exec::url_pairs(&raw.unwrap_or_default()) {
        match k.as_str() {
            "follow" => follow = parse_bool(&v),
            "from_id" => {
                from = v
                    .parse()
                    .map_err(|_| ApiError::bad_request("invalid from_id"))?
            }
            _ => {}
        }
    }
    let from = from.max(1);
    let (tx, rx) = tokio::sync::mpsc::channel::<Bytes>(64);
    tokio::spawn(async move {
        let mut cursor = from;
        let mut ticks = exec.tick.subscribe();
        loop {
            ticks.borrow_and_update();
            let exited = exec.exit_info();
            let (frames, next) = exec.frames_from(cursor);
            cursor = next;
            for f in frames {
                if tx.send(line(&f)).await.is_err() {
                    return;
                }
            }
            if let Some(e) = exited {
                // Everything up to the exit has been delivered.
                let _ = tx.send(line(&exec.exit_frame(&e))).await;
                return;
            }
            if !follow {
                return;
            }
            if ticks.changed().await.is_err() {
                return;
            }
        }
    });
    let stream = futures::StreamExt::map(
        tokio_stream::wrappers::ReceiverStream::new(rx),
        Ok::<_, std::io::Error>,
    );
    Ok(Response::builder()
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .expect("valid response"))
}

fn line(f: &ExecFrame) -> Bytes {
    let mut v = serde_json::to_vec(f).expect("frame serialises");
    v.push(b'\n');
    v.into()
}

/// `POST /v1/exec/{id}/kill` body `{signal, grace_ms}`. Escalates to SIGKILL after the grace period.
pub async fn kill(
    State(state): State<AppState>,
    Path(id): Path<String>,
    body: Option<Json<KillRequest>>,
) -> Result<Json<KillResponse>, ApiError> {
    let exec = state.bg.get(&id)?;
    let req = body.map(|Json(b)| b).unwrap_or_default();
    let sig = process::parse_signal(&req.signal)
        .ok_or_else(|| ApiError::bad_request("invalid signal"))?;
    let running = exec.exit_info().is_none();
    if running {
        // The child leads its own session, so signal the whole process group.
        let _ = signal::killpg(Pid::from_raw(exec.pid as i32), sig);
        let grace = Duration::from_millis(if req.grace_ms > 0 {
            req.grace_ms as u64
        } else {
            5000
        });
        if sig != signal::Signal::SIGKILL {
            let exec = exec.clone();
            tokio::spawn(async move {
                let mut rx = exec.exit.subscribe();
                let exited = tokio::time::timeout(grace, rx.wait_for(|e| e.is_some())).await;
                if exited.is_err() {
                    let _ = signal::killpg(Pid::from_raw(exec.pid as i32), signal::Signal::SIGKILL);
                }
            });
        }
    }
    Ok(Json(KillResponse {
        exec_id: exec.id.clone(),
        pid: exec.pid,
        running: exec.exit_info().is_none(),
        signal_sent: if running {
            sig.as_str().trim_start_matches("SIG").to_string()
        } else {
            String::new()
        },
    }))
}

/// `GET /v1/exec/{id}/wait-exit?timeout=<seconds>`
pub async fn wait_exit(
    State(state): State<AppState>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<WaitExitResponse>, ApiError> {
    let exec = state.bg.get(&id)?;
    let mut timeout = Duration::from_secs(30);
    for (k, v) in crate::exec::url_pairs(&raw.unwrap_or_default()) {
        if k == "timeout" && !v.is_empty() {
            timeout = match v.parse::<u64>() {
                Ok(s) => Duration::from_secs(s),
                Err(_) => dicer_types::parse_go_duration(&v)
                    .map_err(|e| ApiError::bad_request(e.to_string()))?,
            };
        }
    }
    let timeout = timeout.min(MAX_WAIT);
    let mut rx = exec.exit.subscribe();
    let timed_out = tokio::time::timeout(timeout, rx.wait_for(|e| e.is_some()))
        .await
        .is_err();
    let exit = exec.exit_info();
    Ok(Json(WaitExitResponse {
        exec_id: exec.id.clone(),
        running: exit.is_none(),
        exit_code: exit.as_ref().map(|e| e.code),
        signal: exit.as_ref().map(|e| e.signal.clone()).unwrap_or_default(),
        ended_at: exit.as_ref().and_then(|e| e.ended_at),
        timed_out,
    }))
}

/// `DELETE /v1/exec/{id}`: 409 while running, 410 once reaped.
pub async fn reap(
    State(state): State<AppState>,
    Path(id): Path<String>,
) -> Result<Json<ReapResponse>, ApiError> {
    let exec = state.bg.get(&id)?;
    if exec.exit_info().is_none() {
        return Err(ApiError::conflict(format!("exec {id} is still running")));
    }
    state.bg.execs.lock().unwrap().remove(&id);
    state.bg.reaped.lock().unwrap().insert(id.clone());
    state
        .bg
        .reserved
        .fetch_sub(exec.ring_bytes, Ordering::SeqCst);
    Ok(Json(ReapResponse {
        exec_id: id,
        reaped: true,
    }))
}
