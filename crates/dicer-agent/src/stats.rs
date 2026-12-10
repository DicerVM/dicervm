//! `/v1/stats`: a metrics snapshot (camelCase fields, like SlicerVM's vmmeter).

use axum::Json;
use chrono::Utc;
use dicer_types::stats::Snapshot;
use sysinfo::{Disks, Networks, System};

pub async fn stats() -> Json<Snapshot> {
    Json(
        tokio::task::spawn_blocking(collect)
            .await
            .unwrap_or_default(),
    )
}

fn collect() -> Snapshot {
    let Ok(mut sys) = System::new() else {
        return Snapshot::default();
    };
    sys.refresh_memory();
    sys.refresh_cpu_list(sysinfo::CpuRefreshKind::nothing());
    let load = System::load_average().unwrap_or_default();
    let total = sys.total_memory();
    let available = sys.available_memory();
    let used = total.saturating_sub(available);
    let pct = |a: u64, b: u64| {
        if b == 0 {
            0.0
        } else {
            a as f64 * 100.0 / b as f64
        }
    };

    let disks = Disks::new_with_refreshed_list().ok();
    let disks: &[sysinfo::Disk] = disks.as_deref().unwrap_or_default();
    let root = disks
        .iter()
        .find(|d| d.mount_point() == std::path::Path::new("/"));
    let (dtotal, dfree) = root
        .map(|d| (d.total_space(), d.available_space()))
        .unwrap_or_default();
    let (dread, dwrite) = disks.iter().fold((0u64, 0u64), |(r, w), d| {
        let u = d.usage();
        (r + u.total_read_bytes, w + u.total_written_bytes)
    });
    let nets = Networks::new_with_refreshed_list().ok();
    let nets = nets.as_deref();
    let (nrx, ntx) = nets
        .into_iter()
        .flatten()
        .filter(|(name, _)| *name != "lo")
        .fold((0u64, 0u64), |(r, t), (_, n)| {
            (r + n.total_received(), t + n.total_transmitted())
        });
    let read_num = |p: &str| {
        std::fs::read_to_string(p)
            .ok()
            .and_then(|s| s.split_whitespace().next()?.parse::<i64>().ok())
    };

    Snapshot {
        hostname: System::host_name().unwrap_or_default(),
        arch: dicer_types::server::go_arch().into(),
        timestamp: Some(Utc::now()),
        uptime: format!("{}s", System::uptime().unwrap_or_default()),
        total_cpus: sys.cpus().len() as i64,
        total_memory: total,
        memory_used: used,
        memory_available: available,
        memory_used_percent: pct(used, total),
        load_avg1: load.one,
        load_avg5: load.five,
        load_avg15: load.fifteen,
        disk_read_total: dread as f64,
        disk_write_total: dwrite as f64,
        network_read_total: nrx as f64,
        network_write_total: ntx as f64,
        disk_io_inflight: 0,
        open_connections: count_lines("/proc/net/tcp") + count_lines("/proc/net/tcp6"),
        open_files: read_num("/proc/sys/fs/file-nr").unwrap_or_default(),
        entropy: read_num("/proc/sys/kernel/random/entropy_avail").unwrap_or_default(),
        disk_space_total: dtotal,
        disk_space_used: dtotal.saturating_sub(dfree),
        disk_space_free: dfree,
        disk_space_used_percent: pct(dtotal.saturating_sub(dfree), dtotal),
    }
}

fn count_lines(p: &str) -> i64 {
    std::fs::read_to_string(p)
        .map(|s| s.lines().count().saturating_sub(1) as i64)
        .unwrap_or_default()
}
