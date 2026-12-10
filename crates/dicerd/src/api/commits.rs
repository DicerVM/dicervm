use super::{Api, query_all, query_get, query_pairs, wait_timeout};
use crate::{
    manager::{NewVm, WaitFor},
    runtime::DiskSource,
    store::CommitRecord,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, RawQuery, State},
};
use dicer_agent::error::ApiError;
use dicer_types::{
    commit::{
        CommitDeleteResponse, CommitInfo, CommitRequest, CommitResponse, ForkRequest, ForkResponse,
    },
    node::{CreateNodeRequest, NetworkPolicyOverride},
};

fn json_or_default<T: serde::de::DeserializeOwned + Default>(body: &Bytes) -> Result<T, ApiError> {
    if body.iter().all(u8::is_ascii_whitespace) {
        return Ok(T::default());
    }
    serde_json::from_slice(body).map_err(|e| ApiError::bad_request(format!("invalid body: {e}")))
}

fn info(c: &CommitRecord) -> CommitInfo {
    CommitInfo {
        commit_id: c.commit_id.clone(),
        source_hostname: c.source_hostname.clone(),
        source_host_group: c.source_host_group.clone(),
        created_at: c.created_at,
        mode: c.mode.clone(),
        tags: c.tags.clone(),
        labels: c.labels.clone(),
        cache_key: c.cache_key.clone(),
    }
}

pub async fn commit(
    State(api): State<Api>,
    Path(host): Path<String>,
    body: Bytes,
) -> Result<Json<CommitResponse>, ApiError> {
    let req: CommitRequest = json_or_default(&body)?;
    let c = api.mgr.commit(&host, req).await?;
    Ok(Json(CommitResponse {
        hostname: host,
        commit_id: c.commit_id.clone(),
        status: "committed".into(),
        parent_status: if c.mode == "memory" {
            "running".into()
        } else {
            "stopped".into()
        },
        mode: c.mode.clone(),
        tags: c.tags.clone(),
        labels: c.labels.clone(),
        cache_key: c.cache_key.clone(),
    }))
}

pub async fn list(State(api): State<Api>, RawQuery(raw): RawQuery) -> Json<Vec<CommitInfo>> {
    let q = query_pairs(&raw);
    let tags = query_all(&q, "tag");
    let cache_key = query_get(&q, "cache_key").unwrap_or_default();
    let source = query_get(&q, "source").unwrap_or_default();
    let mode = query_get(&q, "mode").unwrap_or_default();
    let mut out: Vec<CommitInfo> = api.mgr.store.read(|s| {
        s.commits
            .values()
            .filter(|c| !c.deleted)
            .filter(|c| tags.iter().all(|t| c.tags.contains(t)))
            .filter(|c| cache_key.is_empty() || c.cache_key == cache_key.trim())
            .filter(|c| source.is_empty() || c.source_hostname == source)
            .filter(|c| mode.is_empty() || c.mode == mode)
            .map(info)
            .collect()
    });
    out.sort_by_key(|c| std::cmp::Reverse(c.created_at));
    Json(out)
}

pub async fn delete(
    State(api): State<Api>,
    Path(id): Path<String>,
) -> Result<Json<CommitDeleteResponse>, ApiError> {
    api.mgr.delete_commit(&id).await?;
    Ok(Json(CommitDeleteResponse {
        commit_id: id,
        status: "deleted".into(),
    }))
}

pub async fn fork(
    State(api): State<Api>,
    Path(id): Path<String>,
    RawQuery(raw): RawQuery,
    body: Bytes,
) -> Result<Json<ForkResponse>, ApiError> {
    let req: ForkRequest = json_or_default(&body)?;
    let q = query_pairs(&raw);
    let wait = WaitFor::parse(&query_get(&q, "wait").unwrap_or_else(|| "agent".into()))?;
    let timeout = wait_timeout(&q)?;
    let c = api
        .mgr
        .store
        .read(|s| s.commits.get(&id).filter(|c| !c.deleted).cloned())
        .ok_or_else(|| ApiError::not_found(format!("commit {id} not found")))?;

    // Inherited tags never carry the source's friendly name (two VMs would share
    // it); a `name=` tag in the request is kept.
    let inherited = c
        .tags_of_source
        .iter()
        .filter(|t| !t.starts_with("name="))
        .cloned();
    let tags: Vec<String> = match (req.tag_mode.as_deref(), req.tags) {
        (Some("replace"), Some(t)) => t,
        (Some("replace"), None) => vec![],
        (None | Some("append") | Some(""), Some(t)) => inherited.chain(t).collect(),
        (None | Some("append") | Some(""), None) => inherited.collect(),
        (Some(m), _) => return Err(ApiError::bad_request(format!("invalid tag_mode {m:?}"))),
    };
    let mut network = c.network.clone();
    if let Some(n) = req.network {
        let ov = network.get_or_insert_with(NetworkPolicyOverride::default);
        if !n.mode.is_empty() {
            ov.mode = n.mode;
        }
        if n.allow.is_some() {
            ov.allow = n.allow;
        }
        if n.drop.is_some() {
            ov.drop = n.drop;
        }
    }
    let memory = c.mode == "memory";
    let fixups = parse_fixups(req.fixups)?;
    if memory {
        check_memory_fork(&c, &fixups, req.vcpu, req.ram_bytes, network.as_ref())?;
    }
    // SlicerVM: forks are persistent unless asked otherwise.
    let persistent = req.persistent.unwrap_or(true);
    let create = CreateNodeRequest {
        cpus: req.vcpu.unwrap_or(c.cpus as i64),
        ram_bytes: req.ram_bytes.unwrap_or(c.ram_bytes as i64),
        persistent,
        tags,
        secrets: req.secrets.unwrap_or(c.secrets.clone()),
        network,
        ..Default::default()
    };
    let resp = api
        .mgr
        .create(NewVm {
            group: c.source_host_group.clone(),
            req: create,
            disk: DiskSource::Commit(id.clone()),
            commit_id: id.clone(),
            fixups,
            memory: if memory { c.memory.clone() } else { None },
        })
        .await?;
    if memory {
        finalise(&api, &resp.hostname, wait, timeout).await?;
    } else {
        api.mgr.wait_ready(&resp.hostname, wait, timeout).await?;
    }
    Ok(Json(ForkResponse {
        hostname: resp.hostname,
        source_hostname: c.source_hostname.clone(),
        commit_id: id,
        status: "forked".into(),
        parent_status: "unchanged".into(),
        child_status: if wait == WaitFor::None {
            "starting".into()
        } else {
            "running".into()
        },
        mode: c.mode.clone(),
        persistent,
    }))
}

const ALL_FIXUPS: [&str; 3] = ["hostname", "machine-id", "ssh-host-keys"];

/// `fixups`: omitted means all; `all` and `none` are accepted on their own.
fn parse_fixups(req: Option<Vec<String>>) -> Result<Vec<String>, ApiError> {
    let all = || ALL_FIXUPS.iter().map(|s| s.to_string()).collect();
    let Some(list) = req else {
        return Ok(all());
    };
    match list.as_slice() {
        [one] if one == "all" => return Ok(all()),
        [one] if one == "none" => return Ok(vec![]),
        _ => {}
    }
    for f in &list {
        if !ALL_FIXUPS.contains(&f.as_str()) {
            return Err(ApiError::bad_request(format!(
                "invalid fixup {f:?} (all and none must be used alone)"
            )));
        }
    }
    Ok(crate::manager::dedup(list))
}

/// What a memory fork cannot change: it resumes the source's RAM and vCPUs,
/// needs a NIC to re-address, and must take on a new identity.
fn check_memory_fork(
    c: &CommitRecord,
    fixups: &[String],
    vcpu: Option<i64>,
    ram_bytes: Option<i64>,
    network: Option<&NetworkPolicyOverride>,
) -> Result<(), ApiError> {
    if c.memory.is_none() {
        return Err(ApiError::conflict(format!(
            "commit {} has no memory snapshot",
            c.commit_id
        )));
    }
    if vcpu.is_some_and(|v| v != c.cpus as i64)
        || ram_bytes.is_some_and(|r| r != c.ram_bytes as i64)
    {
        return Err(ApiError::bad_request(format!(
            "memory forks keep the source's shape ({} vCPU, {} bytes RAM); omit vcpu and ram_bytes",
            c.cpus, c.ram_bytes
        )));
    }
    if network.is_some_and(|n| n.mode == "none") {
        return Err(ApiError::bad_request(
            "memory forks cannot use network mode none",
        ));
    }
    if !ALL_FIXUPS.iter().all(|f| fixups.iter().any(|x| x == f)) {
        return Err(ApiError::bad_request(
            "memory forks require the hostname, machine-id and ssh-host-keys fixups",
        ));
    }
    Ok(())
}

/// Finalise a memory fork. With `wait=none` this runs in the background;
/// either way a failed or timed-out finalisation deletes the child.
async fn finalise(
    api: &Api,
    host: &str,
    wait: WaitFor,
    timeout: std::time::Duration,
) -> Result<(), ApiError> {
    let mgr = api.mgr.clone();
    let host = host.to_string();
    // Detached, so a client disconnect can't leave a half-finalised child.
    let task = tokio::spawn(async move {
        let r = match tokio::time::timeout(timeout, mgr.finalise_fork(&host)).await {
            Ok(r) => r,
            Err(_) => Err(ApiError::new(
                axum::http::StatusCode::REQUEST_TIMEOUT,
                format!("timed out finalising {host}"),
            )),
        };
        if let Err(e) = &r {
            tracing::warn!(
                "{host}: memory fork finalisation failed, deleting it: {}",
                e.message
            );
            let _ = mgr.delete(&host, true).await;
        }
        r
    });
    if wait == WaitFor::None {
        return Ok(());
    }
    task.await.map_err(|e| ApiError::internal(e.to_string()))?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn commit(mode: &str) -> CommitRecord {
        CommitRecord {
            commit_id: "cmt-a-1".into(),
            source_hostname: "a-1".into(),
            source_host_group: "a".into(),
            created_at: chrono::Utc::now(),
            mode: mode.into(),
            tags: vec![],
            labels: Default::default(),
            cache_key: String::new(),
            cpus: 2,
            ram_bytes: 1 << 30,
            secrets: vec![],
            tags_of_source: vec![],
            network: None,
            image: String::new(),
            memory: Some(crate::store::SuspendRecord {
                snapshot: "/s".into(),
                memory: "/m".into(),
            }),
            deleted: false,
        }
    }

    #[test]
    fn fixups() {
        assert_eq!(parse_fixups(None).unwrap().len(), 3);
        assert_eq!(parse_fixups(Some(vec!["all".into()])).unwrap().len(), 3);
        assert!(parse_fixups(Some(vec!["none".into()])).unwrap().is_empty());
        assert!(parse_fixups(Some(vec![])).unwrap().is_empty());
        assert!(parse_fixups(Some(vec!["all".into(), "hostname".into()])).is_err());
        assert!(parse_fixups(Some(vec!["bogus".into()])).is_err());
    }

    #[test]
    fn memory_fork_rules() {
        let c = commit("memory");
        let all = parse_fixups(None).unwrap();
        assert!(check_memory_fork(&c, &all, None, None, None).is_ok());
        assert!(check_memory_fork(&c, &all, Some(2), Some(1 << 30), None).is_ok());
        let e = check_memory_fork(&c, &all, Some(1), None, None).unwrap_err();
        assert_eq!(e.status, axum::http::StatusCode::BAD_REQUEST);
        assert!(check_memory_fork(&c, &all, None, Some(512 << 20), None).is_err());
        assert!(check_memory_fork(&c, &all[..2], None, None, None).is_err());
        let none = NetworkPolicyOverride {
            mode: "none".into(),
            ..Default::default()
        };
        assert!(check_memory_fork(&c, &all, None, None, Some(&none)).is_err());
        let mut no_snap = c.clone();
        no_snap.memory = None;
        let e = check_memory_fork(&no_snap, &all, None, None, None).unwrap_err();
        assert_eq!(e.status, axum::http::StatusCode::CONFLICT);
    }
}
