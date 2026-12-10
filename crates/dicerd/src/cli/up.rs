//! `dicer up --force`: clear what an unclean exit left behind before the
//! daemon starts.

use anyhow::{Context, bail};
use dicerd::config::{Config, Paths};
use std::path::Path;

/// Whether something already answers on the API address in `cfg`.
fn api_in_use(cfg: &Config) -> Option<String> {
    let unix = if !cfg.api.socket.is_empty() {
        Some(&cfg.api.socket)
    } else if cfg.api.bind_address.starts_with('/') || cfg.api.bind_address.starts_with('.') {
        Some(&cfg.api.bind_address)
    } else {
        None
    };
    if let Some(path) = unix {
        return std::os::unix::net::UnixStream::connect(path)
            .ok()
            .map(|_| format!("unix:{path}"));
    }
    let host = match cfg.api.bind_address.as_str() {
        "" | "0.0.0.0" => "127.0.0.1",
        "::" | "[::]" => "::1",
        h => h,
    };
    let addr = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]:{}", cfg.api.port)
    } else {
        format!("{host}:{}", cfg.api.port)
    };
    let sock = std::net::ToSocketAddrs::to_socket_addrs(&addr)
        .ok()?
        .next()?;
    std::net::TcpStream::connect_timeout(&sock, std::time::Duration::from_secs(1))
        .ok()
        .map(|_| addr)
}

/// Kill Firecracker processes left in `<run_dir>/vms/*`. Returns how many
/// run directories were checked.
async fn kill_stale_vmms(run_dir: &Path) -> usize {
    let Ok(entries) = std::fs::read_dir(run_dir.join("vms")) else {
        return 0;
    };
    let mut n = 0;
    for e in entries.flatten() {
        if e.path().is_dir() {
            dicer_vmm::kill_stale(&e.path()).await;
            n += 1;
        }
    }
    n
}

/// Clean up before the daemon starts: stale VMMs under the run directory,
/// then each host group's TAPs, namespaces, nftables chains and bridge.
/// Refuses when another daemon serves the same API address.
pub async fn force_cleanup(cfg: &Config, paths: &Paths) -> anyhow::Result<()> {
    if let Some(addr) = api_in_use(cfg) {
        bail!(
            "another daemon is serving the API at {addr}; stop it before using --force, \
             which would remove its VMs' network devices"
        );
    }
    let n = kill_stale_vmms(&paths.run_dir).await;
    tracing::info!(
        "--force: checked {n} VM run directories under {} for stale VMMs",
        paths.run_dir.display()
    );
    let net = dicer_net::HostNetwork::new()
        .await
        .context("open netlink")?;
    for g in &cfg.host_groups {
        let spec = g.network_spec()?;
        let done = net
            .cleanup_stale_group(&spec)
            .await
            .with_context(|| format!("cleaning up host group {}", g.name))?;
        if done.is_empty() {
            tracing::info!("--force: host group {}: nothing stale", g.name);
        } else {
            tracing::warn!(
                "--force: host group {}: removed links {:?}, namespaces {:?}, chains {:?}, bridge {:?}",
                g.name,
                done.links,
                done.namespaces,
                done.chains,
                done.bridge
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_a_listening_api() {
        let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = l.local_addr().unwrap().port();
        let cfg = Config::parse(&format!(
            "config:\n  api:\n    port: {port}\n    bind_address: 0.0.0.0\n"
        ))
        .unwrap();
        assert_eq!(api_in_use(&cfg), Some(format!("127.0.0.1:{port}")));
        drop(l);
        assert_eq!(api_in_use(&cfg), None);

        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("api.sock");
        let cfg = Config::parse(&format!(
            "config:\n  api:\n    socket: {}\n",
            sock.display()
        ))
        .unwrap();
        assert_eq!(api_in_use(&cfg), None);
        let _l = std::os::unix::net::UnixListener::bind(&sock).unwrap();
        assert!(api_in_use(&cfg).is_some());
    }
}
