//! Boot-time guest setup against a fake daemon boot server on TCP.

use axum::{
    Json, Router,
    extract::State,
    routing::{get, post},
};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use dicer_agent::{
    AppState,
    boot::{self, Boot, BootPaths, BootTarget},
    user::RunAs,
};
use dicer_types::boot::{BootConfig, SecretFile, UserdataResult};
use std::{
    net::SocketAddr,
    os::unix::fs::PermissionsExt,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

#[derive(Clone, Default)]
struct Fake {
    config: Arc<Mutex<BootConfig>>,
    secrets: Arc<Mutex<Vec<SecretFile>>>,
    results: Arc<Mutex<Vec<UserdataResult>>>,
}

async fn fake_server(fake: Fake) -> SocketAddr {
    let app = Router::new()
        .route(
            "/v1/boot",
            get(|State(f): State<Fake>| async move { Json(f.config.lock().unwrap().clone()) }),
        )
        .route(
            "/v1/secrets",
            get(|State(f): State<Fake>| async move { Json(f.secrets.lock().unwrap().clone()) }),
        )
        .route(
            "/v1/userdata",
            post(
                |State(f): State<Fake>, Json(r): Json<UserdataResult>| async move {
                    f.results.lock().unwrap().push(r);
                },
            ),
        )
        .with_state(fake);
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    addr
}

fn secret(name: &str, data: &str, perms: &str) -> SecretFile {
    SecretFile {
        name: name.into(),
        data: B64.encode(data),
        permissions: perms.into(),
        uid: nix::unistd::getuid().as_raw(),
        gid: nix::unistd::getgid().as_raw(),
    }
}

struct Env {
    dir: tempfile::TempDir,
    boot: Arc<Boot>,
    state: AppState,
}

fn env(addr: SocketAddr) -> Env {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path();
    std::fs::create_dir_all(root.join("etc")).unwrap();
    std::fs::create_dir_all(root.join("home")).unwrap();
    let paths = BootPaths {
        etc: root.join("etc"),
        secrets_dir: root.join("run/slicer/secrets"),
        userdata_log: root.join("log/userdata.log"),
        set_kernel_hostname: false,
        user: Some(RunAs {
            uid: nix::unistd::getuid().as_raw(),
            gid: nix::unistd::getgid().as_raw(),
            name: "tester".into(),
            home: root.join("home"),
            shell: "/bin/sh".into(),
        }),
        ca: dicer_agent::ca::CaPaths {
            dir: root.join("usr/local/share/ca-certificates"),
            bundle: root.join("runner/ca.crt"),
            update_store: false,
        },
    };
    let boot = Arc::new(
        Boot::new(BootTarget::Tcp(addr), paths).with_fetch_timeout(Duration::from_secs(5)),
    );
    let state = AppState::new(root.join("state")).with_boot(boot.clone());
    Env { dir, boot, state }
}

fn read(p: impl AsRef<Path>) -> String {
    std::fs::read_to_string(p).unwrap()
}

fn mode(p: impl AsRef<Path>) -> u32 {
    std::fs::metadata(p).unwrap().permissions().mode() & 0o7777
}

#[tokio::test]
async fn boot_applies_config_and_runs_userdata_once() {
    let fake = Fake::default();
    let addr = fake_server(fake.clone()).await;
    let e = env(addr);
    let root = e.dir.path();
    let out = root.join("ud.out");

    // A resolv.conf symlink (as with systemd-resolved) gets replaced.
    std::fs::write(root.join("stub.conf"), "nameserver 127.0.0.53\n").unwrap();
    std::os::unix::fs::symlink(root.join("stub.conf"), root.join("etc/resolv.conf")).unwrap();
    std::fs::write(
        root.join("etc/hosts"),
        "127.0.0.1 localhost\n127.0.1.1 old-name\n",
    )
    .unwrap();
    std::fs::create_dir_all(root.join("home/.ssh")).unwrap();
    std::fs::write(
        root.join("home/.ssh/authorized_keys"),
        "ssh-ed25519 AAAA old",
    )
    .unwrap();

    *fake.config.lock().unwrap() = BootConfig {
        hostname: "vm-1".into(),
        dns_servers: vec!["1.1.1.1".into(), "8.8.8.8".into()],
        ssh_keys: vec!["ssh-ed25519 AAAA old".into(), "ssh-ed25519 BBBB new".into()],
        fixups: vec!["machine-id".into(), "hostname".into()],
        userdata: format!(
            "echo \"user=$TARGET_USER home=$HOME\" > {}\necho hello-log\nexit 3\n",
            out.display()
        ),
        ca_certs: vec![include_str!("data/ca-a.pem").into()],
        ..Default::default()
    };
    *fake.secrets.lock().unwrap() = vec![
        secret("api-key", "s3cret", "0640"),
        secret("token", "tok", ""),
        secret("../escape", "x", ""),
    ];

    boot::run(e.boot.clone(), e.state.clone()).await;

    // hostname / hosts
    assert_eq!(read(root.join("etc/hostname")), "vm-1\n");
    let hosts = read(root.join("etc/hosts"));
    assert!(hosts.contains("127.0.1.1\tvm-1"), "{hosts}");
    assert!(!hosts.contains("old-name"));
    assert!(hosts.contains("127.0.0.1 localhost"));

    // DNS: symlink replaced by a regular file, target untouched.
    let resolv = root.join("etc/resolv.conf");
    assert!(std::fs::symlink_metadata(&resolv).unwrap().is_file());
    assert!(read(&resolv).contains("nameserver 1.1.1.1\nnameserver 8.8.8.8\n"));
    assert_eq!(read(root.join("stub.conf")), "nameserver 127.0.0.53\n");

    // machine-id fixup
    let mid = read(root.join("etc/machine-id"));
    assert_eq!(mid.trim().len(), 32);

    // ssh keys: only the missing one appended.
    let ak = root.join("home/.ssh/authorized_keys");
    assert_eq!(read(&ak), "ssh-ed25519 AAAA old\nssh-ed25519 BBBB new\n");
    assert_eq!(mode(&ak), 0o600);
    assert_eq!(mode(root.join("home/.ssh")), 0o700);

    // secrets
    let sd = root.join("run/slicer/secrets");
    assert_eq!(read(sd.join("api-key")), "s3cret");
    assert_eq!(mode(sd.join("api-key")), 0o640);
    assert_eq!(read(sd.join("token")), "tok");
    assert_eq!(mode(sd.join("token")), 0o600);
    assert_eq!(mode(&sd), 0o755);
    assert!(!root.join("run/slicer/escape").exists());
    assert_eq!(std::fs::read_dir(&sd).unwrap().count(), 2);

    // CA certificates
    let cas: Vec<_> = std::fs::read_dir(root.join("usr/local/share/ca-certificates"))
        .unwrap()
        .flatten()
        .map(|e| e.file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(cas.len(), 1);
    assert!(cas[0].starts_with("dicer-") && cas[0].ends_with(".crt"));
    assert!(read(root.join("runner/ca.crt")).contains("BEGIN CERTIFICATE"));

    // userdata
    assert_eq!(read(&out), "user=tester home=/root\n");
    assert!(read(root.join("log/userdata.log")).contains("hello-log"));
    assert_eq!(read(e.state.userdata_exit_file()).trim(), "3");
    assert_eq!(
        *fake.results.lock().unwrap(),
        vec![UserdataResult { exit_code: 3 }]
    );

    // Health reports the result.
    let app = dicer_agent::router(e.state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let agent = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let h: serde_json::Value = reqwest::get(format!("http://{agent}/v1/health"))
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(h["userdata_ran"], true);
    assert_eq!(h["userdata_exit_code"], 3);

    // Second run (agent restart): idempotent, userdata not re-run, result kept.
    std::fs::remove_file(&out).unwrap();
    boot::clear_userdata_result(&e.state);
    boot::run(e.boot.clone(), e.state.clone()).await;
    assert!(!out.exists(), "userdata ran twice");
    assert_eq!(read(e.state.userdata_exit_file()).trim(), "3");
    assert_eq!(fake.results.lock().unwrap().len(), 1);
    assert_eq!(read(&ak), "ssh-ed25519 AAAA old\nssh-ed25519 BBBB new\n");
    assert_eq!(read(root.join("etc/hosts")), hosts);
    assert_eq!(read(root.join("etc/machine-id")), mid, "fixup re-applied");

    // Secret changes picked up by POST /v1/secrets/sync.
    *fake.secrets.lock().unwrap() = vec![
        secret("api-key", "rotated", "0400"),
        secret("new-one", "n", "0644"),
    ];
    let r: serde_json::Value = reqwest::Client::new()
        .post(format!("http://{agent}/v1/secrets/sync"))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(r["synced"], 2);
    assert_eq!(read(sd.join("api-key")), "rotated");
    assert_eq!(mode(sd.join("api-key")), 0o400);
    assert_eq!(read(sd.join("new-one")), "n");
    assert!(!sd.join("token").exists());
}

#[tokio::test]
async fn empty_userdata_reports_zero_without_post() {
    let fake = Fake::default();
    let addr = fake_server(fake.clone()).await;
    let e = env(addr);
    *fake.config.lock().unwrap() = BootConfig {
        hostname: "vm-2".into(),
        ..Default::default()
    };
    boot::run(e.boot.clone(), e.state.clone()).await;
    assert_eq!(read(e.state.userdata_exit_file()).trim(), "0");
    assert!(fake.results.lock().unwrap().is_empty());
    // No DNS servers: resolv.conf left alone.
    assert!(!e.dir.path().join("etc/resolv.conf").exists());
}

#[tokio::test]
async fn unreachable_host_is_skipped() {
    // Grab a free port, then close it.
    let addr = {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        l.local_addr().unwrap()
    };
    let e = env(addr);
    let boot = Arc::new(
        Boot::new(BootTarget::Tcp(addr), e.boot.paths.clone())
            .with_fetch_timeout(Duration::from_millis(300)),
    );
    tokio::time::timeout(Duration::from_secs(5), boot::run(boot, e.state.clone()))
        .await
        .expect("boot should give up");
    assert!(!e.state.userdata_exit_file().exists());
}

#[tokio::test]
async fn secrets_sync_without_boot_channel_is_503() {
    let dir = tempfile::tempdir().unwrap();
    let app = dicer_agent::router(AppState::new(dir.path().join("state")));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let r = reqwest::Client::new()
        .post(format!("http://{addr}/v1/secrets/sync"))
        .send()
        .await
        .unwrap();
    assert_eq!(r.status(), 503);
}

#[tokio::test]
async fn health_is_503_until_guest_setup_is_done() {
    let fake = Fake::default();
    let addr = fake_server(fake.clone()).await;
    let e = env(addr);
    *fake.config.lock().unwrap() = BootConfig {
        hostname: "vm-h".into(),
        ..Default::default()
    };
    let app = dicer_agent::router(e.state.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let agent = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let status = || async {
        reqwest::get(format!("http://{agent}/v1/health"))
            .await
            .unwrap()
            .status()
    };

    assert_eq!(status().await, 503);
    boot::run(e.boot.clone(), e.state.clone()).await;
    assert_eq!(status().await, 200);
}

#[tokio::test]
async fn health_is_ready_without_boot_channel() {
    let dir = tempfile::tempdir().unwrap();
    let app = dicer_agent::router(AppState::new(dir.path().join("state")));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    let r = reqwest::get(format!("http://{addr}/v1/health"))
        .await
        .unwrap();
    assert_eq!(r.status(), 200);
}
