//! Foreground exec: streaming NDJSON (with full-duplex stdin) and buffered JSON.

use crate::{error::ApiError, process, state::AppState, user};
use axum::{
    Json,
    body::{Body, Bytes},
    extract::{RawQuery, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use chrono::Utc;
use dicer_types::exec::{ExecFrame, ExecQuery, ExecResult, Stdio, frame_type};
use futures::StreamExt;
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    sync::mpsc,
};

pub fn parse_query(raw: Option<String>) -> Result<ExecQuery, ApiError> {
    let raw = raw.unwrap_or_default();
    let pairs: Vec<(String, String)> = url_pairs(&raw);
    ExecQuery::from_pairs(pairs.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .map_err(ApiError::bad_request)
}

/// Decode a query string into ordered pairs, keeping repeated keys.
pub fn url_pairs(raw: &str) -> Vec<(String, String)> {
    form_urlencoded::parse(raw.as_bytes())
        .into_owned()
        .collect()
}

pub fn encode_output(stdio: Stdio, bytes: &[u8]) -> (String, &'static str) {
    match stdio {
        Stdio::Base64 => (B64.encode(bytes), "base64"),
        Stdio::Text => (String::from_utf8_lossy(bytes).into_owned(), ""),
    }
}

/// `POST /v1/exec`.
pub async fn exec(
    State(state): State<AppState>,
    RawQuery(raw): RawQuery,
    body: Body,
) -> Result<Response, ApiError> {
    let q = parse_query(raw)?;
    if q.background {
        return crate::bg::start(state, q).await;
    }
    if q.buffered {
        if q.stdin {
            return Err(ApiError::bad_request(
                "stdin is not supported with buffered=true",
            ));
        }
        return Ok(Json(run_buffered(&q).await).into_response());
    }
    Ok(stream(q, body))
}

async fn run_buffered(q: &ExecQuery) -> ExecResult {
    let who = user::resolve(q.uid, q.gid);
    let started_at = Utc::now();
    let child = match process::spawn(q, &who, false) {
        Ok(c) => c,
        Err(e) => {
            return ExecResult {
                error: format!("failed to start {}: {e}", q.cmd),
                exit_code: process::launch_error_code(&e),
                ..Default::default()
            };
        }
    };
    let pid = child.id().unwrap_or_default() as i64;
    let out = match child.wait_with_output().await {
        Ok(o) => o,
        Err(e) => {
            return ExecResult {
                error: e.to_string(),
                exit_code: 1,
                pid,
                ..Default::default()
            };
        }
    };
    let (exit_code, signal) = process::decode_status(out.status);
    let (stdout, enc) = encode_output(q.stdio, &out.stdout);
    let (stderr, _) = encode_output(q.stdio, &out.stderr);
    ExecResult {
        stdout,
        stderr,
        encoding: enc.to_string(),
        pid,
        started_at: Some(started_at),
        ended_at: Some(Utc::now()),
        signal,
        exit_code,
        error: String::new(),
    }
}

fn ndjson(frame: &ExecFrame) -> Bytes {
    let mut v = serde_json::to_vec(frame).expect("frame serialises");
    v.push(b'\n');
    Bytes::from(v)
}

/// Stream frames as NDJSON. stdin (if requested) is read from the request body
/// concurrently with the response, so the connection is full duplex.
fn stream(q: ExecQuery, body: Body) -> Response {
    let (tx, rx) = mpsc::channel::<ExecFrame>(64);
    tokio::spawn(async move {
        run_streaming(q, body, tx).await;
    });
    let stream = tokio_stream::wrappers::ReceiverStream::new(rx)
        .map(|f| Ok::<_, std::io::Error>(ndjson(&f)));
    Response::builder()
        .status(StatusCode::OK)
        .header(header::CONTENT_TYPE, "application/x-ndjson")
        .header(header::CACHE_CONTROL, "no-cache")
        .body(Body::from_stream(stream))
        .expect("valid response")
}

async fn run_streaming(q: ExecQuery, body: Body, tx: mpsc::Sender<ExecFrame>) {
    let who = user::resolve(q.uid, q.gid);
    let mut child = match process::spawn(&q, &who, q.stdin) {
        Ok(c) => c,
        Err(e) => {
            let _ = tx
                .send(ExecFrame {
                    timestamp: Some(Utc::now()),
                    kind: frame_type::EXIT.into(),
                    error: format!("failed to start {}: {e}", q.cmd),
                    exit_code: process::launch_error_code(&e),
                    ended_at: Some(Utc::now()),
                    ..Default::default()
                })
                .await;
            return;
        }
    };
    let pid = child.id().unwrap_or_default() as i64;
    let now = Utc::now();
    let _ = tx
        .send(ExecFrame {
            timestamp: Some(now),
            kind: frame_type::STARTED.into(),
            pid,
            started_at: Some(now),
            ..Default::default()
        })
        .await;

    if let Some(mut stdin) = child.stdin.take() {
        let mut data = body.into_data_stream();
        tokio::spawn(async move {
            while let Some(Ok(chunk)) = data.next().await {
                if stdin.write_all(&chunk).await.is_err() {
                    break;
                }
            }
            let _ = stdin.shutdown().await;
        });
    }

    let out = child
        .stdout
        .take()
        .map(|r| tokio::spawn(pump(r, frame_type::STDOUT, q.stdio, tx.clone())));
    let err = child
        .stderr
        .take()
        .map(|r| tokio::spawn(pump(r, frame_type::STDERR, q.stdio, tx.clone())));
    if let Some(h) = out {
        let _ = h.await;
    }
    if let Some(h) = err {
        let _ = h.await;
    }
    let (exit_code, signal, error) = match child.wait().await {
        Ok(status) => {
            let (c, s) = process::decode_status(status);
            (c, s, String::new())
        }
        Err(e) => (1, String::new(), e.to_string()),
    };
    let _ = tx
        .send(ExecFrame {
            timestamp: Some(Utc::now()),
            kind: frame_type::EXIT.into(),
            pid,
            ended_at: Some(Utc::now()),
            signal,
            exit_code,
            error,
            ..Default::default()
        })
        .await;
}

async fn pump(
    mut r: impl AsyncRead + Unpin,
    kind: &'static str,
    stdio: Stdio,
    tx: mpsc::Sender<ExecFrame>,
) {
    let mut buf = vec![0u8; 32 * 1024];
    loop {
        match r.read(&mut buf).await {
            Ok(0) | Err(_) => break,
            Ok(n) => {
                let (data, enc) = encode_output(stdio, &buf[..n]);
                // Output goes in the stream-named field, which both SDKs read.
                // (`data` is used by background exec logs.)
                let (stdout, stderr) = if kind == frame_type::STDOUT {
                    (data, String::new())
                } else {
                    (String::new(), data)
                };
                let frame = ExecFrame {
                    timestamp: Some(Utc::now()),
                    kind: kind.into(),
                    encoding: enc.into(),
                    stdout,
                    stderr,
                    ..Default::default()
                };
                if tx.send(frame).await.is_err() {
                    break;
                }
            }
        }
    }
}
