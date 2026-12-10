//! The egress proxy side of a launch: the agent's secret, a proxy client
//! per VM with its allow rules, and the guest helper.

use super::super::client::{Client, seg, status_of};
use super::{
    creds::Credential,
    guest,
    spec::{self, HostRule, ProxySpec, Spec},
};
use anyhow::{Context, bail};
use dicer_proxy::admin::ProxyInfo;
use reqwest::Method;
use serde::Deserialize;
use serde_json::json;
use std::net::IpAddr;

/// The running proxy's listener, checked against the VM's host group.
pub async fn info(c: &Client, group: &str) -> anyhow::Result<(ProxyInfo, IpAddr)> {
    let info: ProxyInfo = c.get("/proxy/v1/info").await.map_err(|e| {
        match status_of(&e).map(|s| s.as_u16()) {
            Some(503) => anyhow::anyhow!(
                "the egress proxy is not running. Agents reach their API through it so that their credentials stay on this host: start it with `dicer proxy up --hostgroup {group} --bind IP` (see docs/agents.md), or pass --copy-credentials to copy the credential files into the VM instead"
            ),
            Some(404) => anyhow::anyhow!(
                "the egress proxy does not report its address (GET /proxy/v1/info); update it"
            ),
            _ => e.context("ask the egress proxy for its address"),
        }
    })?;
    if info.hostgroup != group {
        bail!(
            "the egress proxy serves host group {:?} (its certificates come from that group's CA), not {group:?}; run a proxy for {group} or pick its group with --hostgroup",
            info.hostgroup
        );
    }
    let ip: IpAddr = info
        .bind
        .parse()
        .with_context(|| format!("the proxy reports an invalid address {:?}", info.bind))?;
    if ip.is_unspecified() {
        bail!(
            "the egress proxy listens on {ip}; start it with --bind set to the address VMs should use"
        );
    }
    Ok((info, ip))
}

/// Secret names and hosts of an agent, in rule order.
pub fn secrets(spec: &Spec, p: &ProxySpec) -> Vec<(String, &'static str)> {
    let mut out: Vec<(String, &'static str)> = vec![];
    for r in p.rules {
        if let Some(suffix) = r.secret {
            let name = format!("dicer-{}{suffix}", spec.name);
            if !out.iter().any(|(n, _)| *n == name) {
                out.push((name, r.host));
            }
        }
    }
    out
}

#[derive(Deserialize)]
struct SecretName {
    name: String,
}

/// Hand the credential to the proxy unless this exact value was handed
/// over before and its secrets still exist. Re-adopting an unchanged file
/// would put back a refresh token the proxy may already have rotated.
pub async fn adopt(
    c: &Client,
    spec: &Spec,
    p: &ProxySpec,
    cred: &Credential,
) -> anyhow::Result<()> {
    let have: Vec<SecretName> = c.get("/proxy/v1/secrets").await?;
    let wanted = secrets(spec, p);
    let missing = wanted
        .iter()
        .any(|(n, _)| !have.iter().any(|s| s.name == *n));
    if !missing && cred.adopted_before() {
        return Ok(());
    }
    for (name, host) in &wanted {
        let body = json!({
            "name": name,
            "host": host,
            "type": p.secret_type,
            "value": cred.value,
            "source_file": cred.path.display().to_string(),
            "force": true,
        });
        c.send(c.request(Method::POST, "/proxy/v1/secrets").json(&body))
            .await
            .with_context(|| format!("store proxy secret {name}"))?;
        tracing::info!("Stored proxy secret {name} ({}) for {host}", p.secret_type);
    }
    cred.mark_adopted()
}

#[derive(Deserialize)]
struct Created {
    token: String,
}

/// A new proxy client named after the VM. A stale client of the same name
/// (from an earlier VM with that hostname) is replaced.
pub async fn create_client(c: &Client, name: &str) -> anyhow::Result<String> {
    let body = json!({ "name": name });
    let res = match c
        .send(c.request(Method::POST, "/proxy/v1/clients").json(&body))
        .await
    {
        Err(e) if status_of(&e).is_some_and(|s| s.as_u16() == 409) => {
            delete_client(c, name).await?;
            c.send(c.request(Method::POST, "/proxy/v1/clients").json(&body))
                .await?
        }
        r => r?,
    };
    let created: Created = super::super::client::json(res).await?;
    Ok(created.token)
}

pub async fn client_exists(c: &Client, name: &str) -> anyhow::Result<bool> {
    match c
        .send(c.request(Method::GET, &format!("/proxy/v1/clients/{}", seg(name))))
        .await
    {
        Ok(_) => Ok(true),
        Err(e) if status_of(&e).is_some_and(|s| s.as_u16() == 404) => Ok(false),
        Err(e) => Err(e),
    }
}

pub async fn delete_client(c: &Client, name: &str) -> anyhow::Result<()> {
    match c
        .send(c.request(Method::DELETE, &format!("/proxy/v1/clients/{}", seg(name))))
        .await
    {
        Ok(_) => Ok(()),
        Err(e) if status_of(&e).is_some_and(|s| s.as_u16() == 404) => Ok(()),
        Err(e) => Err(e),
    }
}

async fn allow(c: &Client, client: &str, body: serde_json::Value) -> anyhow::Result<()> {
    let mut body = body;
    body["client"] = json!(client);
    c.send(c.request(Method::POST, "/proxy/v1/allows").json(&body))
        .await
        .with_context(|| format!("allow {client} to reach {}", body["host"]))?;
    Ok(())
}

fn rule_body(spec: &Spec, r: &HostRule) -> serde_json::Value {
    let mut b = json!({ "host": r.host });
    if let Some(suffix) = r.secret {
        b["secret"] = json!(format!("dicer-{}{suffix}", spec.name));
    }
    if !r.methods.is_empty() {
        b["methods"] = json!(r.methods);
    }
    if !r.paths.is_empty() {
        b["paths"] = json!(r.paths);
    }
    b
}

/// The client's rules: the agent's hosts, DNS over HTTPS for the guest
/// helper and, while installing, the download hosts (passthrough, expiring).
pub async fn add_rules(
    c: &Client,
    client: &str,
    spec: &Spec,
    p: &ProxySpec,
    installing: bool,
) -> anyhow::Result<()> {
    for r in p.rules.iter().chain([&spec::DOH]) {
        allow(c, client, rule_body(spec, r)).await?;
    }
    if installing {
        for h in spec::INSTALL_HOSTS {
            allow(
                c,
                client,
                json!({ "host": h, "passthrough": true, "ttl_seconds": spec::INSTALL_TTL_SECS }),
            )
            .await?;
        }
    }
    Ok(())
}

/// Route the guest's traffic through the proxy (`dicer-agent proxy
/// install`, as root). The token goes in the environment of that one
/// command.
pub async fn install_helper(
    c: &Client,
    host: &str,
    info: &ProxyInfo,
    ip: IpAddr,
    token: &str,
) -> anyhow::Result<()> {
    let script = format!(
        "dicer-agent proxy install {ip} --http-port {} --https-port {} >/dev/null",
        info.http_port, info.https_port
    );
    let env = [format!(
        "HTTPS_PROXY=https://proxy:{token}@{ip}:{}",
        info.https_port
    )];
    guest::sh(c, host, Some(0), &script, &env)
        .await?
        .check("install the proxy helper in the guest")?;
    Ok(())
}
