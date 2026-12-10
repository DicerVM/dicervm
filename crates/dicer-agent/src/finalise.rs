//! `POST /v1/finalise`: give a memory fork (hot fork) its own identity.
//!
//! The child resumes with the source's RAM, so everything the source had
//! decided at boot is still in place: hostname, the address on `eth0` (set by
//! the kernel's `ip=`), MAC, machine-id, SSH host keys, the kernel RNG state and
//! a wall clock stopped at capture time. The daemon calls this endpoint while
//! the child is network-quarantined; any failure makes the daemon delete the
//! child, so every step here is mandatory.

use crate::{
    boot::{self, BootPaths},
    error::{ApiError, ApiResult},
    state::AppState,
};
use anyhow::{Context, bail};
use axum::{Json, extract::State};
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use dicer_types::finalise::{FinaliseRequest, FinaliseResponse};
use std::{io::Write, path::Path};

/// Guest network interface configured by the kernel's `ip=`.
const IFACE: &str = "eth0";

pub async fn finalise(
    State(state): State<AppState>,
    Json(req): Json<FinaliseRequest>,
) -> ApiResult<Json<FinaliseResponse>> {
    let paths = state
        .boot
        .as_ref()
        .map(|b| b.paths.clone())
        .unwrap_or_default();
    let resp = tokio::task::spawn_blocking(move || apply(&state, &paths, &req))
        .await
        .map_err(|e| ApiError::internal(e.to_string()))?
        .map_err(|e| {
            tracing::warn!("finalise failed: {e:#}");
            ApiError::internal(format!("finalise: {e:#}"))
        })?;
    Ok(Json(resp))
}

/// Apply every step, stopping at the first failure.
pub fn apply(
    state: &AppState,
    p: &BootPaths,
    req: &FinaliseRequest,
) -> anyhow::Result<FinaliseResponse> {
    let cfg = &req.boot;
    let mut steps = Vec::new();
    let mut done = |s: &str| {
        tracing::info!("finalise: {s}: ok");
        steps.push(s.to_string());
    };
    // The clock first: generated keys and logs should carry the real time.
    if req.unix_nanos > 0 {
        set_clock(req.unix_nanos).context("set clock")?;
        done("clock");
    }
    // Before anything random is generated: every fork starts with the same
    // kernel RNG state.
    if !req.entropy.is_empty() {
        let seed = B64.decode(req.entropy.trim()).context("entropy: base64")?;
        reseed(&seed).context("reseed entropy")?;
        done("entropy");
    }
    if !cfg.hostname.is_empty() {
        boot::apply_hostname(p, &cfg.hostname).context("hostname")?;
        done("hostname");
    }
    for fixup in &cfg.fixups {
        let r = match fixup.as_str() {
            "hostname" => continue, // applied above
            "machine-id" => write_machine_id(&p.etc),
            "ssh-host-keys" => boot::regen_ssh_host_keys(&p.etc),
            other => bail!("unknown fixup {other:?}"),
        };
        r.with_context(|| format!("fixup {fixup}"))?;
        // Same marker as the boot routine, so a later cold boot of this VM
        // doesn't regenerate them again.
        let marker = state.state_dir.join(format!(
            "fixup-{fixup}-{}.done",
            boot::short_hash(&[&cfg.hostname])
        ));
        let _ = std::fs::create_dir_all(&state.state_dir);
        let _ = std::fs::write(marker, b"");
        done(fixup);
    }
    if !cfg.ip.is_empty() {
        configure_network(&req.mac, &cfg.ip, &cfg.gateway).context("network")?;
        done("network");
    }
    if !cfg.dns_servers.is_empty() {
        boot::apply_dns(&p.etc, &cfg.dns_servers).context("dns")?;
        done("dns");
    }
    if !cfg.ssh_keys.is_empty() {
        boot::install_ssh_keys(
            &p.user.clone().unwrap_or_else(crate::user::default_user),
            &cfg.ssh_keys,
        )
        .context("ssh keys")?;
        done("ssh keys");
    }
    boot::apply_secrets(&p.secrets_dir, &req.secrets).context("secrets")?;
    done("secrets");
    // Userdata ran in the source; it is disk state and is not run again, also
    // not when this VM is later rebooted.
    if let Ok(code) = std::fs::read_to_string(state.userdata_exit_file()) {
        let marker = boot::userdata_marker(state, cfg);
        let _ = std::fs::create_dir_all(&state.state_dir);
        let _ = boot::write_atomic(&marker, code.as_bytes(), 0o644, None);
    }
    Ok(FinaliseResponse {
        hostname: cfg.hostname.clone(),
        steps,
    })
}

fn set_clock(unix_nanos: i64) -> anyhow::Result<()> {
    use nix::libc;
    let ts = libc::timespec {
        tv_sec: unix_nanos.div_euclid(1_000_000_000) as libc::time_t,
        tv_nsec: unix_nanos.rem_euclid(1_000_000_000) as libc::c_long,
    };
    // SAFETY: `ts` is a valid timespec for the duration of the call.
    if unsafe { libc::clock_settime(libc::CLOCK_REALTIME, &ts) } != 0 {
        return Err(std::io::Error::last_os_error().into());
    }
    Ok(())
}

// RNDRESEEDCRNG = _IO('R', 0x07)
nix::ioctl_none!(rnd_reseed_crng, b'R', 0x07);

/// Mix `seed` into the input pool and force the CRNG to reseed from it, so
/// forks stop producing the same random numbers right away.
fn reseed(seed: &[u8]) -> anyhow::Result<()> {
    use std::os::fd::AsRawFd;
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .open("/dev/urandom")
        .context("open /dev/urandom")?;
    f.write_all(seed).context("write /dev/urandom")?;
    // SAFETY: plain ioctl without arguments on an open /dev/urandom.
    unsafe { rnd_reseed_crng(f.as_raw_fd()) }.context("RNDRESEEDCRNG")?;
    Ok(())
}

/// A fresh machine-id from the kernel RNG (the agent's own userspace RNG state
/// was cloned with the rest of the source's memory).
fn write_machine_id(etc: &Path) -> anyhow::Result<()> {
    let mut b = [0u8; 16];
    std::fs::File::open("/dev/urandom")
        .and_then(|mut f| std::io::Read::read_exact(&mut f, &mut b))
        .context("read /dev/urandom")?;
    let id = format!("{}\n", hex::encode(b));
    boot::write_atomic(&etc.join("machine-id"), id.as_bytes(), 0o444, None)
}

/// The `ip` commands that move `eth0` to the child's MAC and address.
pub fn network_commands(mac: &str, ip: &str, gateway: &str) -> Vec<Vec<String>> {
    let mut cmds: Vec<Vec<&str>> = vec![vec!["link", "set", "dev", IFACE, "down"]];
    if !mac.is_empty() {
        cmds.push(vec!["link", "set", "dev", IFACE, "address", mac]);
    }
    cmds.push(vec!["addr", "flush", "dev", IFACE]);
    cmds.push(vec!["neigh", "flush", "dev", IFACE]);
    cmds.push(vec!["addr", "add", ip, "dev", IFACE]);
    cmds.push(vec!["link", "set", "dev", IFACE, "up"]);
    if !gateway.is_empty() {
        cmds.push(vec![
            "route", "replace", "default", "via", gateway, "dev", IFACE,
        ]);
    }
    cmds.into_iter()
        .map(|c| c.into_iter().map(String::from).collect())
        .collect()
}

fn configure_network(mac: &str, ip: &str, gateway: &str) -> anyhow::Result<()> {
    let ip_bin = boot::find_program("ip").context("iproute2 (ip) is not installed")?;
    for args in network_commands(mac, ip, gateway) {
        let out = std::process::Command::new(&ip_bin)
            .args(&args)
            .output()
            .with_context(|| format!("run ip {}", args.join(" ")))?;
        if !out.status.success() {
            bail!(
                "ip {}: {}",
                args.join(" "),
                String::from_utf8_lossy(&out.stderr).trim()
            );
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_steps() {
        let c = network_commands("02:aa:00:00:00:05", "10.0.0.5/24", "10.0.0.1");
        let flat: Vec<String> = c.iter().map(|a| a.join(" ")).collect();
        assert_eq!(flat[0], "link set dev eth0 down");
        assert_eq!(flat[1], "link set dev eth0 address 02:aa:00:00:00:05");
        assert!(flat.contains(&"addr add 10.0.0.5/24 dev eth0".to_string()));
        assert_eq!(
            flat.last().unwrap(),
            "route replace default via 10.0.0.1 dev eth0"
        );
        let c = network_commands("", "10.0.0.5/24", "");
        assert!(c.iter().all(|a| !a.contains(&"address".to_string())));
        assert!(c.iter().all(|a| a[0] != "route"));
    }

    #[test]
    fn files_only() {
        let d = tempfile::tempdir().unwrap();
        let etc = d.path().join("etc");
        std::fs::create_dir_all(&etc).unwrap();
        std::fs::write(etc.join("machine-id"), "old\n").unwrap();
        let state = AppState::new(d.path().join("state"));
        std::fs::create_dir_all(&state.state_dir).unwrap();
        std::fs::write(state.userdata_exit_file(), "0\n").unwrap();
        let p = BootPaths {
            etc: etc.clone(),
            secrets_dir: d.path().join("secrets"),
            userdata_log: d.path().join("ud.log"),
            set_kernel_hostname: false,
            user: None,
            ca: crate::ca::CaPaths {
                dir: d.path().join("ca"),
                bundle: d.path().join("ca.crt"),
                update_store: false,
            },
        };
        std::fs::create_dir_all(&p.secrets_dir).unwrap();
        std::fs::write(p.secrets_dir.join("stale"), "x").unwrap();
        let req = FinaliseRequest {
            boot: dicer_types::boot::BootConfig {
                hostname: "child-7".into(),
                fixups: vec!["hostname".into(), "machine-id".into()],
                userdata: "echo hi".into(),
                ..Default::default()
            },
            ..Default::default()
        };
        let r = apply(&state, &p, &req).unwrap();
        assert_eq!(r.steps, ["hostname", "machine-id", "secrets"]);
        assert_eq!(
            std::fs::read_to_string(etc.join("hostname")).unwrap(),
            "child-7\n"
        );
        let id = std::fs::read_to_string(etc.join("machine-id")).unwrap();
        assert_eq!(id.trim().len(), 32);
        assert!(!p.secrets_dir.join("stale").exists());
        assert!(boot::userdata_marker(&state, &req.boot).exists());
        let bad = FinaliseRequest {
            boot: dicer_types::boot::BootConfig {
                fixups: vec!["bogus".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(apply(&state, &p, &bad).is_err());
    }
}
