use super::{Api, query_get, query_pairs, wait_timeout};
use crate::{
    agent,
    manager::{NewVm, WaitFor},
    runtime::DiskSource,
};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, RawQuery, State},
    http::StatusCode,
    response::IntoResponse,
};
use dicer_agent::error::ApiError;
use dicer_types::{
    node::{CreateNodeRequest, DeleteResponse, HostGroup, Node},
    server::go_arch,
    stats::{NodeStat, Snapshot},
};
use std::time::Duration;

pub async fn host_groups(State(api): State<Api>) -> Json<Vec<HostGroup>> {
    let nodes = api.mgr.nodes(None, None, None).await;
    Json(
        api.mgr
            .cfg
            .host_groups
            .iter()
            .map(|g| HostGroup {
                max_count: g.max_count as i64,
                name: g.name.clone(),
                count: nodes.iter().filter(|n| n.host_group == g.name).count() as i64,
                ram_bytes: g.ram_bytes() as i64,
                cpus: g.vcpu as i64,
                arch: go_arch().into(),
                gpu_count: 0,
            })
            .collect(),
    )
}

fn tag_filter(raw: &Option<String>) -> Result<(Option<String>, Option<String>), ApiError> {
    let q = query_pairs(raw);
    let tag = query_get(&q, "tag").filter(|s| !s.is_empty());
    let prefix = query_get(&q, "tag_prefix").filter(|s| !s.is_empty());
    if tag.is_some() && prefix.is_some() {
        return Err(ApiError::bad_request(
            "tag and tag_prefix are mutually exclusive",
        ));
    }
    Ok((tag, prefix))
}

pub async fn list_group(
    State(api): State<Api>,
    Path(group): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Vec<Node>>, ApiError> {
    api.mgr.group(&group)?;
    let (tag, prefix) = tag_filter(&raw)?;
    Ok(Json(
        api.mgr
            .nodes(Some(&group), tag.as_deref(), prefix.as_deref())
            .await,
    ))
}

pub async fn list_all(
    State(api): State<Api>,
    RawQuery(raw): RawQuery,
) -> Result<Json<Vec<Node>>, ApiError> {
    let (tag, prefix) = tag_filter(&raw)?;
    Ok(Json(
        api.mgr.nodes(None, tag.as_deref(), prefix.as_deref()).await,
    ))
}

pub async fn create(
    State(api): State<Api>,
    Path(group): Path<String>,
    RawQuery(raw): RawQuery,
    body: Bytes,
) -> Result<impl IntoResponse, ApiError> {
    let req: CreateNodeRequest = if body.iter().all(u8::is_ascii_whitespace) {
        CreateNodeRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(format!("invalid body: {e}")))?
    };
    let q = query_pairs(&raw);
    let wait = WaitFor::parse(&query_get(&q, "wait").unwrap_or_default())?;
    let timeout = wait_timeout(&q)?;
    let g = api.mgr.group(&group)?.clone();
    let image = api.mgr.cfg.image_for(&g);
    let resp = api
        .mgr
        .create(NewVm {
            group,
            req,
            disk: DiskSource::Image(image),
            commit_id: String::new(),
            fixups: vec![],
            memory: None,
        })
        .await?;
    api.mgr.wait_ready(&resp.hostname, wait, timeout).await?;
    Ok((StatusCode::CREATED, Json(resp)))
}

pub async fn delete(
    State(api): State<Api>,
    Path((group, host)): Path<(String, String)>,
    RawQuery(raw): RawQuery,
) -> Result<Json<DeleteResponse>, ApiError> {
    let rec = api.mgr.record(&host)?;
    if rec.group != group {
        return Err(ApiError::not_found(format!(
            "VM {host} not found in host group {group}"
        )));
    }
    let force =
        query_get(&query_pairs(&raw), "force").is_some_and(|v| dicer_types::exec::parse_bool(&v));
    let removed = api.mgr.delete(&host, force).await?;
    Ok(Json(DeleteResponse {
        message: "Node deleted".into(),
        disk_removed: removed.to_string(),
        error: String::new(),
    }))
}

async fn stat_for(api: &Api, node: &Node) -> NodeStat {
    let mut stat = NodeStat {
        hostname: node.hostname.clone(),
        ip: node.ip.clone(),
        created_at: node.created_at,
        snapshot: None,
        error: String::new(),
    };
    let inst = match api.mgr.vm(&node.hostname).await {
        Ok(vm) if !vm.is_paused() => vm.instance().await,
        _ => None,
    };
    match inst {
        None => stat.error = "VM is not running".into(),
        Some(inst) => {
            match tokio::time::timeout(
                Duration::from_secs(3),
                agent::get_json::<Snapshot>(inst.as_ref(), "/v1/stats"),
            )
            .await
            {
                Ok(Ok(s)) => stat.snapshot = Some(s),
                Ok(Err(e)) => stat.error = format!("{e:#}"),
                Err(_) => stat.error = "timed out".into(),
            }
        }
    }
    stat
}

pub async fn all_stats(State(api): State<Api>) -> Json<Vec<NodeStat>> {
    let nodes = api.mgr.nodes(None, None, None).await;
    Json(futures::future::join_all(nodes.iter().map(|n| stat_for(&api, n))).await)
}

/// Returns an array, as the Go SDK expects.
pub async fn one_stats(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<Json<Vec<NodeStat>>, ApiError> {
    let rec = api.mgr.record(&host)?;
    let node = api.mgr.node(&rec).await;
    Ok(Json(vec![stat_for(&api, &node).await]))
}
