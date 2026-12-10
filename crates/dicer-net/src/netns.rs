//! Named network namespaces, compatible with `ip netns` (`/run/netns/<name>`).
//!
//! `setns(2)` only moves the calling thread, so every operation that has to
//! happen inside a namespace runs on a dedicated short-lived OS thread, never
//! on a tokio worker.

use std::fs::{self, File, OpenOptions};
use std::future::Future;
use std::io;
use std::os::fd::AsFd;
use std::path::{Path, PathBuf};
use std::pin::Pin;

use anyhow::Context;
use nix::mount::{MntFlags, MsFlags, mount, umount2};
use nix::sched::{CloneFlags, setns, unshare};

pub const NETNS_DIR: &str = "/run/netns";

/// `NSFS_MAGIC` from `linux/magic.h`.
const NSFS_MAGIC: i64 = 0x6e73_6673;

/// Path of the named namespace.
pub fn path(name: &str) -> PathBuf {
    Path::new(NETNS_DIR).join(name)
}

/// Moves the calling thread into the namespace at `path`. Meant for
/// `std::process::Command::pre_exec`, e.g. to start Firecracker inside a
/// VM's namespace.
pub fn enter(path: &Path) -> io::Result<()> {
    let f = File::open(path)?;
    setns(f.as_fd(), CloneFlags::CLONE_NEWNET).map_err(io::Error::from)
}

fn is_netns(path: &Path) -> bool {
    let Ok(f) = File::open(path) else {
        return false;
    };
    // `f_type`'s width differs between architectures.
    #[allow(clippy::unnecessary_cast)]
    nix::sys::statfs::fstatfs(&f)
        .map(|s| s.filesystem_type().0 as i64 == NSFS_MAGIC)
        .unwrap_or(false)
}

/// Makes `/run/netns` a shared mount point so namespaces mounted later are
/// visible in other mount namespaces, the way iproute2 does. Best effort.
fn make_dir_shared() {
    let dir = Path::new(NETNS_DIR);
    let shared = || {
        mount(
            None::<&str>,
            dir,
            None::<&str>,
            MsFlags::MS_SHARED | MsFlags::MS_REC,
            None::<&str>,
        )
    };
    if shared().is_err() {
        let _ = mount(
            Some(dir),
            dir,
            None::<&str>,
            MsFlags::MS_BIND | MsFlags::MS_REC,
            None::<&str>,
        );
        let _ = shared();
    }
}

fn create_blocking(name: &str) -> io::Result<()> {
    let target = path(name);
    fs::create_dir_all(NETNS_DIR)?;
    if is_netns(&target) {
        return Ok(());
    }
    // A leftover regular file (e.g. from a crash mid-create): start again.
    let _ = fs::remove_file(&target);
    make_dir_shared();
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&target)?;
    let res = unshare(CloneFlags::CLONE_NEWNET)
        .and_then(|()| {
            mount(
                Some("/proc/thread-self/ns/net"),
                &target,
                None::<&str>,
                MsFlags::MS_BIND,
                None::<&str>,
            )
        })
        .map_err(io::Error::from);
    if res.is_err() {
        let _ = fs::remove_file(&target);
    }
    res
}

/// Creates the named namespace (like `ip netns add`). Idempotent.
pub async fn create(name: &str) -> anyhow::Result<()> {
    let name = name.to_string();
    // The thread that unshares is thrown away afterwards.
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("dicer-netns".into())
        .spawn(move || {
            let _ = tx.send(create_blocking(&name));
        })?;
    rx.await
        .context("netns thread died")?
        .context("creating network namespace")
}

/// Deletes the named namespace (like `ip netns del`). Missing is fine. The
/// namespace itself lives on while a process (e.g. Firecracker) is in it.
pub async fn delete(name: &str) -> anyhow::Result<()> {
    let target = path(name);
    tokio::task::spawn_blocking(move || -> io::Result<()> {
        match umount2(&target, MntFlags::MNT_DETACH) {
            Ok(()) | Err(nix::errno::Errno::EINVAL) | Err(nix::errno::Errno::ENOENT) => {}
            Err(e) => return Err(e.into()),
        }
        match fs::remove_file(&target) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e),
            _ => Ok(()),
        }
    })
    .await?
    .context("deleting network namespace")
}

pub type NsFuture<T> = Pin<Box<dyn Future<Output = anyhow::Result<T>>>>;

/// Runs `f` inside the namespace at `ns`, on a fresh thread with its own
/// single-threaded runtime and a netlink connection opened inside the
/// namespace.
pub async fn run_in<T, F>(ns: PathBuf, f: F) -> anyhow::Result<T>
where
    T: Send + 'static,
    F: FnOnce(rtnetlink::Handle) -> NsFuture<T> + Send + 'static,
{
    let (tx, rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .name("dicer-netns".into())
        .spawn(move || {
            let run = || -> anyhow::Result<T> {
                enter(&ns).with_context(|| format!("entering {}", ns.display()))?;
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                rt.block_on(async move {
                    // The socket belongs to the namespace it is opened in.
                    let (conn, handle, _) = rtnetlink::new_connection()?;
                    tokio::spawn(conn);
                    f(handle).await
                })
            };
            let _ = tx.send(run());
        })?;
    rx.await.context("netns thread died")?
}
