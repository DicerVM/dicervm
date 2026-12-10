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
        parent_status: "stopped".into(),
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
    let fixups = req.fixups.unwrap_or_else(|| {
        vec![
            "hostname".into(),
            "machine-id".into(),
            "ssh-host-keys".into(),
        ]
    });
    for f in &fixups {
        if !matches!(f.as_str(), "hostname" | "machine-id" | "ssh-host-keys") {
            return Err(ApiError::bad_request(format!("invalid fixup {f:?}")));
        }
    }
    let persistent = req.persistent.unwrap_or(false);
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
        })
        .await?;
    api.mgr.wait_ready(&resp.hostname, wait, timeout).await?;
    Ok(Json(ForkResponse {
        hostname: resp.hostname,
        source_hostname: c.source_hostname.clone(),
        commit_id: id,
        status: "forked".into(),
        parent_status: String::new(),
        child_status: if wait == WaitFor::None {
            "starting".into()
        } else {
            "running".into()
        },
        mode: c.mode.clone(),
        persistent,
    }))
}
