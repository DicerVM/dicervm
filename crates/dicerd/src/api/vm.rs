use super::{Api, query_get, query_pairs, wait_timeout};
use crate::{agent, manager::WaitFor};
use axum::{
    Json,
    body::Bytes,
    extract::{Path, RawQuery, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use dicer_agent::error::ApiError;
use dicer_types::{
    exec::{BgExecInfo, parse_bool},
    node::{
        AgentHealth, BgExecSummary, LogsResponse, NetworkPolicy, ShutdownRequest, VmDescription,
        VmNetworkDescription, VmTagUpdate, VmTags,
    },
};

pub async fn describe(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<Json<VmDescription>, ApiError> {
    let rec = api.mgr.record(&host)?;
    let node = api.mgr.node(&rec).await;
    let vm = api.mgr.vm(&host).await?;
    let g = api.mgr.group(&rec.group)?;
    let spec = g
        .network_spec()
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let to_strings = |v: &[dicer_net::Ipv4Net]| v.iter().map(|n| n.to_string()).collect::<Vec<_>>();
    let host_group = NetworkPolicy {
        allow: to_strings(&spec.allow),
        drop: to_strings(&spec.drop),
    };
    let mut effective = host_group.clone();
    if let Some(ov) = &rec.network {
        if let Some(a) = &ov.allow {
            effective.allow = a.clone();
        }
        if let Some(d) = &ov.drop {
            effective.drop = d.clone();
        }
    }
    let mode = if rec.offline {
        "none".to_string()
    } else {
        match spec.mode {
            dicer_net::Mode::Bridge => "bridge".into(),
            dicer_net::Mode::Isolated => "isolated".into(),
            dicer_net::Mode::Macvtap => "macvtap".into(),
        }
    };
    let bg_execs = match (vm.is_paused(), vm.instance().await) {
        (false, Some(inst)) => agent::get_json::<Vec<BgExecInfo>>(inst.as_ref(), "/v1/exec")
            .await
            .ok()
            .map(|v| {
                v.into_iter()
                    .map(|i| BgExecSummary {
                        exec_id: i.exec_id,
                        command: i.command,
                        pid: i.pid,
                        state: if i.running {
                            "running".into()
                        } else {
                            "exited".into()
                        },
                        started_at: Some(i.started_at),
                        exit_code: i.exit_code,
                    })
                    .collect()
            }),
        _ => None,
    };
    Ok(Json(VmDescription {
        node,
        storage: "devmapper".into(),
        image: rec.image.clone(),
        commit_id: rec.commit_id.clone(),
        parent_commit_id: rec.parent_commit_id.clone(),
        network: VmNetworkDescription {
            mode,
            source: if rec
                .network
                .as_ref()
                .is_some_and(|n| n.allow.is_some() || n.drop.is_some())
            {
                "vm".into()
            } else {
                "host_group".into()
            },
            host_group,
            r#override: rec.network.clone(),
            effective,
        },
        open_agent_connections: vm
            .open_connections
            .load(std::sync::atomic::Ordering::SeqCst),
        bg_execs,
    }))
}

pub async fn get_tags(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<Json<VmTags>, ApiError> {
    let rec = api.mgr.record(&host)?;
    Ok(Json(VmTags {
        hostname: host,
        tags: rec.tags,
    }))
}

/// Apply a tag update: `replace` excludes `add`/`remove`; `name` sets or clears
/// the `name=` tag; `replace` keeps an existing `name=` unless it brings one.
pub fn apply_tags(current: &[String], u: &VmTagUpdate) -> Result<Vec<String>, String> {
    if u.replace.is_some() && (!u.add.is_empty() || !u.remove.is_empty()) {
        return Err("replace cannot be combined with add or remove".into());
    }
    let mut tags: Vec<String> = current.to_vec();
    if let Some(r) = &u.replace {
        let old_name = tags.iter().find(|t| t.starts_with("name=")).cloned();
        tags = r.clone();
        if let Some(n) = old_name
            && !tags.iter().any(|t| t.starts_with("name="))
        {
            tags.push(n);
        }
    }
    tags.retain(|t| !u.remove.contains(t));
    tags.extend(u.add.iter().cloned());
    if let Some(name) = &u.name {
        tags.retain(|t| !t.starts_with("name="));
        if !name.is_empty() {
            tags.push(format!("name={name}"));
        }
    }
    Ok(crate::manager::dedup(tags))
}

pub async fn patch_tags(
    State(api): State<Api>,
    Path(host): Path<String>,
    Json(u): Json<VmTagUpdate>,
) -> Result<Json<VmTags>, ApiError> {
    api.mgr.record(&host)?;
    let mut result = Err(String::new());
    api.mgr
        .store
        .update(|s| {
            if let Some(n) = s.nodes.get_mut(&host) {
                result = apply_tags(&n.tags, &u);
                if let Ok(t) = &result {
                    n.tags = t.clone();
                }
            }
        })
        .map_err(|e| ApiError::internal(e.to_string()))?;
    let tags = result.map_err(ApiError::bad_request)?;
    Ok(Json(VmTags {
        hostname: host,
        tags,
    }))
}

async fn fetch_health(api: &Api, host: &str) -> Result<AgentHealth, ApiError> {
    let vm = api.mgr.vm(host).await?;
    if vm.is_paused() {
        return Err(ApiError::conflict(format!("VM {host} is paused")));
    }
    let inst = vm
        .instance()
        .await
        .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "VM is not running"))?;
    let mut h = agent::get_json::<AgentHealth>(inst.as_ref(), "/v1/health")
        .await
        .map_err(|e| {
            ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                format!("agent not ready: {e:#}"),
            )
        })?;
    if h.ip.is_empty()
        && let Ok(rec) = api.mgr.record(host)
    {
        h.ip = rec.ip.split('/').next().unwrap_or_default().to_string();
    }
    Ok(h)
}

pub async fn health(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<Json<AgentHealth>, ApiError> {
    Ok(Json(fetch_health(&api, &host).await?))
}

pub async fn health_head(State(api): State<Api>, Path(host): Path<String>) -> StatusCode {
    match fetch_health(&api, &host).await {
        Ok(_) => StatusCode::OK,
        Err(e) => e.status,
    }
}

pub async fn logs(
    State(api): State<Api>,
    Path(host): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<LogsResponse>, ApiError> {
    api.mgr.record(&host)?;
    let lines: usize = match query_get(&query_pairs(&raw), "lines").filter(|s| !s.is_empty()) {
        Some(n) => n
            .parse()
            .map_err(|_| ApiError::bad_request("invalid lines"))?,
        None => 20,
    };
    let path = api.mgr.paths.console_log(&host);
    let text = tokio::fs::read(&path)
        .await
        .map(|b| String::from_utf8_lossy(&b).into_owned())
        .unwrap_or_default();
    let all: Vec<&str> = text.lines().collect();
    let start = if lines == 0 {
        0
    } else {
        all.len().saturating_sub(lines)
    };
    let content = all[start..].join("\n");
    Ok(Json(LogsResponse {
        hostname: host,
        lines: (all.len() - start) as i64,
        content,
    }))
}

fn ok_text(msg: &str) -> Response {
    (StatusCode::OK, msg.to_string()).into_response()
}

/// Go sends `?action=&force=`; the TS SDK sends a JSON body `{action}`.
pub async fn shutdown(
    State(api): State<Api>,
    Path(host): Path<String>,
    RawQuery(raw): RawQuery,
    body: Bytes,
) -> Result<Response, ApiError> {
    let q = query_pairs(&raw);
    let body: ShutdownRequest = if body.iter().all(u8::is_ascii_whitespace) {
        ShutdownRequest::default()
    } else {
        serde_json::from_slice(&body)
            .map_err(|e| ApiError::bad_request(format!("invalid body: {e}")))?
    };
    let action = query_get(&q, "action")
        .filter(|a| !a.is_empty())
        .unwrap_or(body.action);
    if !matches!(action.as_str(), "" | "shutdown" | "reboot") {
        return Err(ApiError::bad_request(format!("invalid action {action:?}")));
    }
    let force = body.force || query_get(&q, "force").is_some_and(|v| parse_bool(&v));
    api.mgr.shutdown(&host, force).await?;
    Ok(ok_text(&format!("VM {host} stopped")))
}

pub async fn pause(State(api): State<Api>, Path(host): Path<String>) -> Result<Response, ApiError> {
    api.mgr.pause(&host).await?;
    Ok(ok_text(&format!("VM {host} paused")))
}

pub async fn resume(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<Response, ApiError> {
    api.mgr.resume(&host).await?;
    Ok(ok_text(&format!("VM {host} resumed")))
}

pub async fn suspend(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<Response, ApiError> {
    api.mgr.suspend(&host).await?;
    Ok(ok_text(&format!("VM {host} suspended")))
}

pub async fn restore(
    State(api): State<Api>,
    Path(host): Path<String>,
    RawQuery(raw): RawQuery,
) -> Result<Json<serde_json::Value>, ApiError> {
    let q = query_pairs(&raw);
    let wait = WaitFor::parse(&query_get(&q, "wait").unwrap_or_default())?;
    let timeout = wait_timeout(&q)?;
    api.mgr.restore(&host).await?;
    if wait != WaitFor::None {
        // A restored VM resumes where it was; only the agent needs to answer.
        api.mgr.wait_ready(&host, WaitFor::Agent, timeout).await?;
    }
    Ok(Json(serde_json::json!({"status": "restored"})))
}

pub async fn relaunch(
    State(api): State<Api>,
    Path(host): Path<String>,
) -> Result<impl IntoResponse, ApiError> {
    Ok(Json(api.mgr.relaunch(&host).await?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn upd(json: &str) -> VmTagUpdate {
        serde_json::from_str(json).unwrap()
    }

    #[test]
    fn tag_rules() {
        let cur = vec!["a".to_string(), "name=x".to_string()];
        assert_eq!(
            apply_tags(&cur, &upd(r#"{"add":["b"],"remove":["a"]}"#)).unwrap(),
            ["name=x", "b"]
        );
        assert_eq!(
            apply_tags(&cur, &upd(r#"{"replace":["c"]}"#)).unwrap(),
            ["c", "name=x"]
        );
        assert_eq!(
            apply_tags(&cur, &upd(r#"{"replace":["name=y"]}"#)).unwrap(),
            ["name=y"]
        );
        assert_eq!(apply_tags(&cur, &upd(r#"{"name":""}"#)).unwrap(), ["a"]);
        assert_eq!(
            apply_tags(&cur, &upd(r#"{"name":"z"}"#)).unwrap(),
            ["a", "name=z"]
        );
        assert!(apply_tags(&cur, &upd(r#"{"replace":[],"add":["q"]}"#)).is_err());
    }
}
