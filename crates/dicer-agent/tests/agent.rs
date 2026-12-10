//! End-to-end tests of the agent over TCP, using the wire formats the SlicerVM
//! SDKs expect.

use base64::{Engine, engine::general_purpose::STANDARD as B64};
use dicer_types::{exec::ExecFrame, fs::FsInfo, shell as proto};
use futures::{SinkExt, StreamExt};
use std::{net::SocketAddr, time::Duration};
use tokio_tungstenite::tungstenite::{Message, client::IntoClientRequest};

async fn start() -> (String, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let app = dicer_agent::router(dicer_agent::AppState::new(dir.path().join("state")));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr: SocketAddr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (format!("http://{addr}"), dir)
}

fn frames(body: &str) -> Vec<ExecFrame> {
    body.lines()
        .filter(|l| !l.is_empty())
        .map(|l| serde_json::from_str(l).unwrap())
        .collect()
}

fn text_of(frames: &[ExecFrame], kind: &str) -> String {
    frames
        .iter()
        .filter(|f| f.kind == kind)
        .map(|f| {
            // Foreground exec uses stdout/stderr; background logs use data.
            let raw = [&f.data, &f.stdout, &f.stderr]
                .into_iter()
                .find(|s| !s.is_empty())
                .cloned()
                .unwrap_or_default();
            if f.encoding == "base64" {
                String::from_utf8(B64.decode(&raw).unwrap()).unwrap()
            } else {
                raw
            }
        })
        .collect()
}

#[tokio::test]
async fn health_reports_uptime() {
    let (base, _d) = start().await;
    let h: serde_json::Value = reqwest::get(format!("{base}/v1/health"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(h["agent_uptime"].as_i64().unwrap() > 0);
    assert!(h.get("userdata_ran").is_none());
}

#[tokio::test]
async fn exec_streams_typed_frames() {
    let (base, _d) = start().await;
    let c = reqwest::Client::new();
    let body = c
        .post(format!("{base}/v1/exec?cmd=sh&args=-c&args=echo%20out;%20echo%20err%201>%262;%20exit%203&stdio=base64"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let fs = frames(&body);
    assert_eq!(fs[0].kind, "started");
    assert!(fs[0].pid > 0);
    assert_eq!(text_of(&fs, "stdout"), "out\n");
    assert_eq!(text_of(&fs, "stderr"), "err\n");
    let last = fs.last().unwrap();
    assert_eq!((last.kind.as_str(), last.exit_code), ("exit", 3));
    // Only the last frame may look terminal to the Go client.
    assert!(fs[..fs.len() - 1].iter().all(|f| !f.is_terminal()));
}

#[tokio::test]
async fn exec_with_shell_and_env() {
    let (base, _d) = start().await;
    let body = reqwest::Client::new()
        .post(format!(
            "{base}/v1/exec?cmd=echo%20$FOO%20$(pwd)&shell=/bin/sh&env=FOO=bar&cwd=/tmp"
        ))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(text_of(&frames(&body), "stdout"), "bar /tmp\n");
}

#[tokio::test]
async fn exec_launch_failure_is_one_terminal_frame() {
    let (base, _d) = start().await;
    let body = reqwest::Client::new()
        .post(format!("{base}/v1/exec?cmd=/definitely/not/here"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let fs = frames(&body);
    assert_eq!(fs.len(), 1);
    assert_eq!(fs[0].exit_code, 127);
    assert!(!fs[0].error.is_empty());
}

#[tokio::test]
async fn exec_buffered() {
    let (base, _d) = start().await;
    let r: serde_json::Value = reqwest::Client::new()
        .post(format!("{base}/v1/exec?cmd=printf&args=hi&buffered=true"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["stdout"], "hi");
    assert_eq!(r["exit_code"], 0);
}

/// stdin must be consumed while the response is already streaming.
#[tokio::test]
async fn exec_stdin_is_full_duplex() {
    let (base, _d) = start().await;
    let (tx, rx) = tokio::sync::mpsc::channel::<Result<Vec<u8>, std::io::Error>>(4);
    let body = reqwest::Body::wrap_stream(tokio_stream::wrappers::ReceiverStream::new(rx));
    let resp = reqwest::Client::new()
        .post(format!("{base}/v1/exec?cmd=cat&stdin=true"))
        .body(body);
    let send = tokio::spawn(resp.send());
    tx.send(Ok(b"ping\n".to_vec())).await.unwrap();
    let resp = send.await.unwrap().unwrap();
    let mut stream = resp.bytes_stream();
    let mut seen = String::new();
    // Read until the echo of the first chunk arrives, with stdin still open.
    while !seen.contains("ping") {
        let chunk = tokio::time::timeout(Duration::from_secs(5), stream.next())
            .await
            .expect("no echo before EOF");
        seen.push_str(&String::from_utf8_lossy(&chunk.unwrap().unwrap()));
    }
    tx.send(Ok(b"pong\n".to_vec())).await.unwrap();
    drop(tx);
    while let Some(c) = stream.next().await {
        seen.push_str(&String::from_utf8_lossy(&c.unwrap()));
    }
    let fs = frames(&seen);
    assert_eq!(text_of(&fs, "stdout"), "ping\npong\n");
    assert_eq!(fs.last().unwrap().kind, "exit");
}

#[tokio::test]
async fn background_exec_lifecycle() {
    let (base, _d) = start().await;
    let c = reqwest::Client::new();
    let r = c
        .post(format!(
            "{base}/v1/exec?background=true&cmd=sh&args=-c&args=echo%20a;%20sleep%200.2;%20echo%20b"
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 201);
    let started: serde_json::Value = r.json().await.unwrap();
    let id = started["exec_id"].as_str().unwrap().to_string();
    assert!(id.starts_with("ex_"));

    // Deleting a running exec is a conflict.
    assert_eq!(
        c.delete(format!("{base}/v1/exec/{id}"))
            .send()
            .await
            .unwrap()
            .status(),
        409
    );

    let w: serde_json::Value = c
        .get(format!("{base}/v1/exec/{id}/wait-exit?timeout=5"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(w["running"], false);
    assert_eq!(w["exit_code"], 0);
    assert_eq!(w["timed_out"], false);

    let logs = c
        .get(format!("{base}/v1/exec/{id}/logs"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let fs = frames(&logs);
    assert_eq!(text_of(&fs, "stdout"), "a\nb\n");
    assert!(fs.iter().filter(|f| f.kind == "stdout").all(|f| f.id > 0));
    assert_eq!(fs.last().unwrap().kind, "exit");

    let from2 = c
        .get(format!("{base}/v1/exec/{id}/logs?from_id=2"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    assert_eq!(text_of(&frames(&from2), "stdout"), "b\n");

    let list: Vec<serde_json::Value> = c
        .get(format!("{base}/v1/exec"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(list.len(), 1);

    assert_eq!(
        c.delete(format!("{base}/v1/exec/{id}"))
            .send()
            .await
            .unwrap()
            .status(),
        200
    );
    assert_eq!(
        c.get(format!("{base}/v1/exec/{id}"))
            .send()
            .await
            .unwrap()
            .status(),
        410
    );
}

#[tokio::test]
async fn background_exec_kill_and_follow() {
    let (base, _d) = start().await;
    let c = reqwest::Client::new();
    let started: serde_json::Value = c
        .post(format!(
            "{base}/v1/exec?background=true&cmd=sh&args=-c&args=echo%20up;%20sleep%2030"
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let id = started["exec_id"].as_str().unwrap().to_string();
    let follow = tokio::spawn({
        let (c, base, id) = (c.clone(), base.clone(), id.clone());
        async move {
            c.get(format!("{base}/v1/exec/{id}/logs?follow=true"))
                .send()
                .await
                .unwrap()
                .text()
                .await
                .unwrap()
        }
    });
    tokio::time::sleep(Duration::from_millis(200)).await;
    let k: serde_json::Value = c
        .post(format!("{base}/v1/exec/{id}/kill"))
        .json(&serde_json::json!({"signal": "TERM", "grace_ms": 500}))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(k["signal_sent"].as_str().unwrap().contains("TERM"));
    let logs = tokio::time::timeout(Duration::from_secs(5), follow)
        .await
        .unwrap()
        .unwrap();
    let fs = frames(&logs);
    assert_eq!(text_of(&fs, "stdout"), "up\n");
    let exit = fs.last().unwrap();
    assert_eq!(exit.kind, "exit");
    assert_eq!(exit.signal, "TERM");
}

#[tokio::test]
async fn background_exec_gap_frame() {
    let (base, _d) = start().await;
    let c = reqwest::Client::new();
    // 3 lines of 600 bytes into a 1000-byte ring: the first is evicted.
    let script = "for i in 1 2 3; do head -c 599 /dev/zero | tr '\\\\0' x; echo; sleep 0.05; done";
    let url = format!(
        "{base}/v1/exec?background=true&ring_bytes=1000&cmd=sh&args=-c&args={}",
        form_urlencoded::byte_serialize(script.as_bytes()).collect::<String>()
    );
    let started: serde_json::Value = c.post(url).send().await.unwrap().json().await.unwrap();
    let id = started["exec_id"].as_str().unwrap();
    c.get(format!("{base}/v1/exec/{id}/wait-exit"))
        .send()
        .await
        .unwrap();
    let logs = c
        .get(format!("{base}/v1/exec/{id}/logs?from_id=1"))
        .send()
        .await
        .unwrap()
        .text()
        .await
        .unwrap();
    let fs = frames(&logs);
    assert_eq!(fs[0].kind, "gap");
    assert!(fs[0].dropped_bytes > 0);
}

#[tokio::test]
async fn cp_binary_and_tar_roundtrip() {
    let (base, d) = start().await;
    let c = reqwest::Client::new();
    let root = d.path().join("files");
    let file = root.join("nested/dir/hello.txt");
    let r = c
        .post(format!(
            "{base}/v1/cp?path={}&mode=binary&permissions=0640",
            file.display()
        ))
        .body("hello")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200, "{}", r.text().await.unwrap());

    let r = c
        .get(format!("{base}/v1/cp?path={}&mode=binary", file.display()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["x-slicer-file-mode"], "0640");
    assert_eq!(r.text().await.unwrap(), "hello");

    // Binary read of a directory fails with the legacy probe message.
    let r = c
        .get(format!("{base}/v1/cp?path={}&mode=binary", root.display()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 400);
    assert!(
        r.text()
            .await
            .unwrap()
            .contains("must specify a file not a directory")
    );

    // A tar of a directory holds its contents, with relative names.
    let tar = c
        .get(format!("{base}/v1/cp?path={}&mode=tar", root.display()))
        .send()
        .await
        .unwrap()
        .bytes()
        .await
        .unwrap();
    assert_eq!(&tar[257..262], b"ustar");
    let names: Vec<String> = tar::Archive::new(&tar[..])
        .entries()
        .unwrap()
        .map(|e| e.unwrap().path().unwrap().to_string_lossy().into_owned())
        .collect();
    assert!(
        names.contains(&"nested/dir/hello.txt".to_string()),
        "{names:?}"
    );

    // Upload the tar somewhere else.
    let copy = d.path().join("copy");
    let r = c
        .post(format!("{base}/v1/cp?path={}&mode=tar", copy.display()))
        .body(tar.to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(
        std::fs::read_to_string(copy.join("nested/dir/hello.txt")).unwrap(),
        "hello"
    );

    // Missing file is 404.
    let r = c
        .get(format!("{base}/v1/cp?path={}/nope", root.display()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
    // Unknown mode is reported the way the Go SDK's fallback expects.
    let r = c
        .get(format!("{base}/v1/cp?path={}&mode=bogus", file.display()))
        .send()
        .await
        .unwrap();
    assert!(r.text().await.unwrap().contains("invalid mode: bogus"));
}

#[tokio::test]
async fn cp_v1_placement_and_metadata() {
    let (base, d) = start().await;
    let c = reqwest::Client::new();
    let dest = d.path().join("dest");
    std::fs::create_dir(&dest).unwrap();
    // Upload into an existing directory → dest/source_name.
    let r = c
        .post(format!(
            "{base}/v1/cp?path={}&mode=cp-v1-binary&copy_semantics=cp-v1&source_name=a.txt&source_type=file",
            dest.display()
        ))
        .body("A")
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    assert_eq!(std::fs::read_to_string(dest.join("a.txt")).unwrap(), "A");

    // Download a directory recursively: tar + metadata headers.
    let r = c
        .get(format!(
            "{base}/v1/cp?path={}&mode=cp-v1-recursive&copy_semantics=cp-v1",
            dest.display()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["x-slicer-source-type"], "directory");
    assert_eq!(
        r.headers()["x-slicer-source-name-base64"],
        dicer_types::cp::encode_source_name("dest")
    );

    // Download a file with cp-v1-binary.
    let r = c
        .get(format!(
            "{base}/v1/cp?path={}/a.txt&mode=cp-v1-binary&copy_semantics=cp-v1",
            dest.display()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.headers()["x-slicer-source-type"], "file");
    assert_eq!(r.text().await.unwrap(), "A");
}

#[tokio::test]
async fn fs_operations() {
    let (base, d) = start().await;
    let c = reqwest::Client::new();
    let p = d.path().join("x/y");
    let r = c
        .post(format!("{base}/v1/fs/mkdir"))
        .json(&serde_json::json!({"path": p, "recursive": true, "mode": "0700"}))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let st: FsInfo = c
        .get(format!("{base}/v1/fs/stat?path={}", p.display()))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!((st.kind.as_str(), st.mode.as_str()), ("directory", "0700"));
    let root: serde_json::Value = c
        .get(format!("{base}/v1/fs/stat?path=/"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert!(root["mtime"].is_string());
    let ls: Vec<FsInfo> = c
        .get(format!(
            "{base}/v1/fs/readdir?path={}",
            d.path().join("x").display()
        ))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(ls[0].name, "y");
    let r = c
        .delete(format!(
            "{base}/v1/fs/remove?path={}&recursive=true",
            d.path().join("x").display()
        ))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
    let r = c
        .get(format!("{base}/v1/fs/stat?path={}", p.display()))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 404);
}

#[tokio::test]
async fn fs_watch_one_shot() {
    let (base, d) = start().await;
    let dir = d.path().to_path_buf();
    let url = format!(
        "{base}/v1/fs/watch?paths={}&one_shot=true&debounce=50ms&timeout=5s",
        dir.display()
    );
    let resp = reqwest::get(url).await.unwrap();
    assert_eq!(resp.headers()["content-type"], "text/event-stream");
    tokio::time::sleep(Duration::from_millis(100)).await;
    std::fs::write(dir.join("new.txt"), "x").unwrap();
    let body = tokio::time::timeout(Duration::from_secs(5), resp.text())
        .await
        .unwrap()
        .unwrap();
    assert!(body.contains("event: watch"), "{body}");
    assert!(body.contains("new.txt"), "{body}");
}

#[tokio::test]
async fn shell_session() {
    let (base, _d) = start().await;
    let url = format!("{}/v1/shell?shell=/bin/sh", base.replace("http", "ws"));
    let (mut ws, _) = tokio_tungstenite::connect_async(url).await.unwrap();
    ws.send(Message::Binary(
        proto::encode(proto::WINDOW_SIZE, &[0, 0, 0, 100, 0, 0, 0, 30]).into(),
    ))
    .await
    .unwrap();
    ws.send(Message::Binary(
        proto::encode(proto::DATA, b"echo marker$((40+2)); stty size; exit\n").into(),
    ))
    .await
    .unwrap();
    let mut out = Vec::new();
    let mut closed = false;
    while let Ok(Some(Ok(msg))) = tokio::time::timeout(Duration::from_secs(5), ws.next()).await {
        if let Message::Binary(b) = msg {
            for (kind, payload) in proto::decode(&b).unwrap() {
                match kind {
                    proto::DATA => out.extend_from_slice(payload),
                    proto::SESSION_CLOSE => closed = true,
                    _ => {}
                }
            }
        }
    }
    let out = String::from_utf8_lossy(&out);
    assert!(out.contains("marker42"), "{out}");
    assert!(out.contains("30 100"), "{out}");
    assert!(closed);
}

#[tokio::test]
async fn forward_tcp() {
    let (base, _d) = start().await;
    let echo = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let echo_addr = echo.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut s, _) = echo.accept().await.unwrap();
        let (mut r, mut w) = s.split();
        tokio::io::copy(&mut r, &mut w).await.unwrap();
    });
    let mut req = format!("{}/v1/forward", base.replace("http", "ws"))
        .into_client_request()
        .unwrap();
    req.headers_mut()
        .insert("X-Inlets-Upstream", echo_addr.to_string().parse().unwrap());
    req.headers_mut()
        .insert("X-Inlets-Mode", "local".parse().unwrap());
    let (mut ws, resp) = tokio_tungstenite::connect_async(req).await.unwrap();
    assert_eq!(resp.status(), 101);
    ws.send(Message::Binary(b"hello"[..].into())).await.unwrap();
    let Some(Ok(Message::Binary(b))) = ws.next().await else {
        panic!("no echo")
    };
    assert_eq!(&b[..], b"hello");
}

#[test]
fn chunked_upload_finalise() {
    use sha2::{Digest, Sha256};
    let d = tempfile::tempdir().unwrap();
    let session = d.path().join(".slicer-upload-0123");
    std::fs::create_dir_all(session.join("chunks")).unwrap();
    let parts: [&[u8]; 2] = [b"hello ", b"world"];
    let mut chunks = Vec::new();
    for (i, p) in parts.iter().enumerate() {
        std::fs::write(session.join(format!("chunks/{i:06}.chunk")), p).unwrap();
        chunks.push(serde_json::json!({"index": i, "size": p.len(), "sha256": hex::encode(Sha256::digest(p))}));
    }
    let dest = d.path().join("out");
    std::fs::create_dir(&dest).unwrap();
    let manifest = serde_json::json!({
        "version": 2, "mode": "binary", "destination": dest, "uid": 0, "gid": 0,
        "size": 11, "copy_semantics": "cp-v1", "source_name": "greeting.txt", "source_type": "file",
        "chunks": chunks,
    });
    let mpath = session.join("manifest.json");
    std::fs::write(&mpath, manifest.to_string()).unwrap();
    dicer_agent::upload::finalise(&mpath, None, None).unwrap();
    assert_eq!(
        std::fs::read_to_string(dest.join("greeting.txt")).unwrap(),
        "hello world"
    );
    assert!(!session.exists());
}
