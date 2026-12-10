//! Integration tests against a real containerd. They need root (the socket
//! is root-owned) and, for the root disk test, a devmapper thin pool (see
//! `scripts/setup-devmapper.sh`). Run them with:
//!
//! ```sh
//! CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_RUNNER='sudo -E' \
//!   cargo test -p dicer-image --test containerd -- --ignored --test-threads=1
//! ```
//!
//! Environment:
//! - `DICER_TEST_SOCKET` (default `/run/containerd/containerd.sock`)
//! - `DICER_TEST_SNAPSHOTTER` (default `devmapper`)
//! - `DICER_TEST_IMAGE` (default `docker.io/library/alpine:3.20`)
//!
//! They use the `dicer-test` namespace, not `dicer`.

use std::path::PathBuf;

use dicer_image::{ImageConfig, ImageService};

fn config() -> ImageConfig {
    let mut cfg = ImageConfig {
        namespace: "dicer-test".into(),
        ..ImageConfig::default()
    };
    if let Ok(s) = std::env::var("DICER_TEST_SOCKET") {
        cfg.socket = PathBuf::from(s);
    }
    if let Ok(s) = std::env::var("DICER_TEST_SNAPSHOTTER") {
        cfg.snapshotter = s;
    }
    cfg
}

fn image() -> String {
    std::env::var("DICER_TEST_IMAGE").unwrap_or_else(|_| "docker.io/library/alpine:3.20".into())
}

#[tokio::test]
#[ignore = "needs root and containerd; see the module docs"]
async fn pull_is_idempotent_and_extracts_files() {
    let svc = ImageService::connect(config()).await.unwrap();
    let img = svc.pull(&image()).await.unwrap();
    assert!(img.digest.starts_with("sha256:"), "{img:?}");
    assert!(img.chain_id.starts_with("sha256:"), "{img:?}");
    assert_eq!(img.arch, dicer_image::host_arch());

    let again = svc.pull(&image()).await.unwrap();
    assert_eq!(img, again);

    let dir = tempfile::tempdir().unwrap();
    // On Alpine /etc/os-release is a relative symlink into /usr/lib.
    let dest = dir.path().join("os-release");
    svc.extract_file(&img, "/etc/os-release", &dest)
        .await
        .unwrap();
    let text = std::fs::read_to_string(&dest).unwrap();
    assert!(text.contains("ID="), "{text}");

    let err = svc
        .extract_file(&img, "/does/not/exist", &dir.path().join("x"))
        .await
        .unwrap_err();
    assert!(
        err.chain()
            .any(|e| e.downcast_ref::<dicer_image::NotFound>().is_some()),
        "{err:#}"
    );
    assert!(!dir.path().join("x").exists());
}

#[tokio::test]
#[ignore = "needs root, containerd and a devmapper thin pool; see the module docs"]
async fn root_disk_lifecycle() {
    let svc = ImageService::connect(config()).await.unwrap();
    let img = svc.pull(&image()).await.unwrap();

    let (disk, disk2, commit) = ("it-disk", "it-disk-2", "it-commit");
    // Clean up after an earlier failed run.
    let _ = svc.remove_root_disk(disk2).await;
    let _ = svc.remove_commit(commit).await;
    let _ = svc.remove_root_disk(disk).await;

    let rd = svc.prepare_root_disk(&img, disk, 0).await.unwrap();
    assert_eq!(rd.key, disk);
    assert!(rd.device.exists(), "{rd:?}");
    // Preparing again returns the same disk.
    assert_eq!(svc.prepare_root_disk(&img, disk, 0).await.unwrap(), rd);

    svc.commit_root_disk(disk, commit).await.unwrap();
    let rd2 = svc.prepare_from_commit(commit, disk2, 0).await.unwrap();
    assert!(rd2.device.exists(), "{rd2:?}");

    // The commit cannot go while a disk depends on it.
    assert!(svc.remove_commit(commit).await.is_err());

    svc.remove_root_disk(disk2).await.unwrap();
    svc.remove_root_disk(disk2).await.unwrap();
    svc.remove_commit(commit).await.unwrap();
    svc.remove_commit(commit).await.unwrap();
    // The committed disk's key is gone already; removal is still fine.
    svc.remove_root_disk(disk).await.unwrap();
}

fn device_size(p: &std::path::Path) -> u64 {
    use std::io::{Seek, SeekFrom};
    std::fs::File::open(p)
        .unwrap()
        .seek(SeekFrom::End(0))
        .unwrap()
}

#[tokio::test]
#[ignore = "needs root, containerd and a devmapper thin pool; see the module docs"]
async fn root_disk_sizes() {
    let svc = ImageService::connect(config()).await.unwrap();
    let img = svc.pull(&image()).await.unwrap();
    let disk = "it-size";
    let _ = svc.remove_root_disk(disk).await;

    let base = {
        let rd = svc.prepare_root_disk(&img, disk, 0).await.unwrap();
        let s = device_size(&rd.device);
        svc.remove_root_disk(disk).await.unwrap();
        s
    };
    // Below the base size: refused, and nothing is left behind.
    assert!(svc.prepare_root_disk(&img, disk, base / 2).await.is_err());
    let rd = svc
        .prepare_root_disk(&img, disk, base + (1 << 30))
        .await
        .unwrap();
    assert_eq!(device_size(&rd.device), base + (1 << 30));
    // An existing disk keeps its size when asked for less.
    svc.prepare_root_disk(&img, disk, base).await.unwrap();
    assert_eq!(device_size(&rd.device), base + (1 << 30));
    svc.remove_root_disk(disk).await.unwrap();
}
