//! `vm commit` and `vm fork`.

use super::{
    client::{Client, query, seg},
    output::{print_json, table},
};
use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use dicer_types::commit::{
    CommitDeleteResponse, CommitInfo, CommitRequest, CommitResponse, ForkNetwork, ForkRequest,
    ForkResponse,
};
use std::collections::BTreeMap;

#[derive(Args)]
#[command(args_conflicts_with_subcommands = true, subcommand_negates_reqs = true)]
pub struct CommitArgs {
    #[command(subcommand)]
    pub sub: Option<CommitSub>,
    /// VM to commit (hostname or name).
    #[arg(required = true)]
    pub host: Option<String>,
    /// Commit tag (repeatable).
    #[arg(long = "tag", short = 't')]
    pub tags: Vec<String>,
    /// Commit label key=value (repeatable).
    #[arg(long = "label", short = 'l')]
    pub labels: Vec<String>,
    /// Cache key for finding this commit later.
    #[arg(long)]
    pub cache_key: Option<String>,
    /// Capture memory as well as disk (hot fork) from a running VM.
    #[arg(long)]
    pub memory: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
    /// Print only the commit ID.
    #[arg(long, short = 'q')]
    pub quiet: bool,
}

#[derive(Subcommand)]
pub enum CommitSub {
    /// List commits.
    #[command(visible_alias = "ls")]
    List {
        /// Only commits with this tag (repeatable; all must match).
        #[arg(long = "tag", short = 't')]
        tags: Vec<String>,
        /// Only commits with this cache key.
        #[arg(long)]
        cache_key: Option<String>,
        /// Only commits of this source VM.
        #[arg(long)]
        source: Option<String>,
        /// Only commits of this mode (`disk` or `memory`).
        #[arg(long)]
        mode: Option<String>,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Delete a commit that no VM uses.
    #[command(visible_aliases = ["rm", "remove"])]
    Delete {
        /// Commit ID.
        id: String,
    },
}

#[derive(Args)]
pub struct ForkArgs {
    /// Commit ID.
    pub commit: String,
    /// Wait for the guest agent and fork finalisation (default).
    #[arg(long, overrides_with = "no_wait")]
    pub wait: bool,
    /// Return once the fork is accepted.
    #[arg(long)]
    pub no_wait: bool,
    /// How long to wait (Go duration).
    #[arg(long)]
    pub timeout: Option<String>,
    /// Ephemeral fork: its disk is discarded when it stops.
    #[arg(long)]
    pub rm: bool,
    /// Friendly name for the new VM.
    #[arg(long, short = 'n')]
    pub name: Option<String>,
    /// Tag for the new VM (repeatable).
    #[arg(long = "tag", short = 't')]
    pub tags: Vec<String>,
    /// Replace the inherited tags instead of adding to them.
    #[arg(long)]
    pub replace_tags: bool,
    /// Secret grant (repeatable); replaces the inherited grants.
    #[arg(long = "secret", value_delimiter = ',')]
    pub secrets: Vec<String>,
    /// Clear inherited secret grants.
    #[arg(long, conflicts_with = "secrets")]
    pub no_secrets: bool,
    /// Identity fix-up to apply: hostname, machine-id, ssh-host-keys (repeatable).
    #[arg(long = "fixup")]
    pub fixups: Vec<String>,
    /// Skip every identity fix-up.
    #[arg(long, conflicts_with = "fixups")]
    pub no_fixups: bool,
    /// vCPUs (at most the source's host group's).
    #[arg(long, alias = "cpus")]
    pub cpu: Option<i64>,
    /// RAM in MiB.
    #[arg(long, conflicts_with = "ram_gb")]
    pub ram_mb: Option<i64>,
    /// RAM in GiB.
    #[arg(long)]
    pub ram_gb: Option<f64>,
    /// Network mode: `none` for no NIC.
    #[arg(long)]
    pub network: Option<String>,
    /// Egress allow rule, CIDR (repeatable); replaces the inherited list.
    #[arg(long)]
    pub allow: Vec<String>,
    /// Clear the inherited allow list.
    #[arg(long, conflicts_with = "allow")]
    pub no_allow: bool,
    /// Egress drop rule, CIDR (repeatable); replaces the inherited list.
    #[arg(long)]
    pub drop: Vec<String>,
    /// Clear the inherited drop list.
    #[arg(long, conflicts_with = "drop")]
    pub no_drop: bool,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
    /// Print only the new hostname.
    #[arg(long, short = 'q')]
    pub quiet: bool,
}

pub async fn commit(c: &Client, a: CommitArgs) -> anyhow::Result<i32> {
    match a.sub {
        Some(CommitSub::List {
            tags,
            cache_key,
            source,
            mode,
            json,
        }) => {
            let mut q: Vec<(&str, &str)> = tags.iter().map(|t| ("tag", t.as_str())).collect();
            if let Some(k) = &cache_key {
                q.push(("cache_key", k));
            }
            if let Some(s) = &source {
                q.push(("source", s));
            }
            if let Some(m) = &mode {
                q.push(("mode", m));
            }
            let list: Vec<CommitInfo> = c.get(&format!("/vm/commits{}", query(q))).await?;
            if json {
                print_json(&list)?;
                return Ok(0);
            }
            let rows: Vec<Vec<String>> = list
                .iter()
                .map(|i| {
                    vec![
                        i.commit_id.clone(),
                        i.source_hostname.clone(),
                        i.source_host_group.clone(),
                        i.mode.clone(),
                        i.created_at.format("%Y-%m-%d %H:%M:%S").to_string(),
                        i.cache_key.clone(),
                        i.tags.join(","),
                    ]
                })
                .collect();
            table(
                &[
                    "COMMIT ID",
                    "SOURCE",
                    "HOST GROUP",
                    "MODE",
                    "CREATED",
                    "CACHE KEY",
                    "TAGS",
                ],
                &rows,
            );
            Ok(0)
        }
        Some(CommitSub::Delete { id }) => {
            let r: CommitDeleteResponse = c.delete(&format!("/vm/commits/{}", seg(&id))).await?;
            println!("Deleted commit {}", r.commit_id);
            Ok(0)
        }
        None => {
            let reference = a.host.context("a VM is required")?;
            let host = c.resolve(&reference).await?;
            let mut labels = BTreeMap::new();
            for l in &a.labels {
                let (k, v) = l
                    .split_once('=')
                    .with_context(|| format!("label {l:?} is not key=value"))?;
                labels.insert(k.to_string(), v.to_string());
            }
            let req = CommitRequest {
                mode: if a.memory {
                    "memory".into()
                } else {
                    String::new()
                },
                tags: a.tags,
                labels,
                cache_key: a.cache_key.unwrap_or_default(),
            };
            let r: CommitResponse = c
                .post(&format!("/vm/{}/commit", seg(&host)), Some(&req))
                .await?;
            if a.json {
                print_json(&r)?;
            } else if a.quiet {
                println!("{}", r.commit_id);
            } else {
                println!("Committed {} as {}", r.hostname, r.commit_id);
            }
            Ok(0)
        }
    }
}

pub async fn fork(c: &Client, a: &ForkArgs) -> anyhow::Result<i32> {
    let tags = a.tags.clone();
    // The fork API drops `name=` tags, so the name is set once the child exists.
    if let Some(name) = &a.name {
        super::vm::check_new_name(c, name, &tags).await?;
    }
    let list = |flag: bool, v: &Vec<String>| -> Option<Vec<String>> {
        if flag {
            Some(vec![])
        } else if v.is_empty() {
            None
        } else {
            Some(v.clone())
        }
    };
    let network = ForkNetwork {
        mode: a.network.clone().unwrap_or_default(),
        allow: list(a.no_allow, &a.allow),
        drop: list(a.no_drop, &a.drop),
    };
    for f in &a.fixups {
        if !matches!(f.as_str(), "hostname" | "machine-id" | "ssh-host-keys") {
            bail!("unknown fixup {f:?} (want hostname, machine-id or ssh-host-keys)");
        }
    }
    let ram_bytes = match (a.ram_mb, a.ram_gb) {
        (Some(mb), _) => Some(mb << 20),
        (_, Some(gb)) => Some((gb * (1u64 << 30) as f64) as i64),
        _ => None,
    };
    let req = ForkRequest {
        network: (network != ForkNetwork::default()).then_some(network),
        tags: (!tags.is_empty() || a.replace_tags).then_some(tags),
        tag_mode: (a.replace_tags || !a.tags.is_empty())
            .then(|| if a.replace_tags { "replace" } else { "append" }.to_string()),
        secrets: list(a.no_secrets, &a.secrets),
        persistent: Some(!a.rm),
        fixups: list(a.no_fixups, &a.fixups),
        vcpu: a.cpu,
        ram_bytes,
    };
    let wait = if a.no_wait { "none" } else { "agent" };
    let mut q = vec![("wait", wait)];
    if let Some(t) = &a.timeout {
        q.push(("timeout", t));
    }
    let r: ForkResponse = c
        .post(
            &format!("/vm/commits/{}/fork{}", seg(&a.commit), query(q)),
            Some(&req),
        )
        .await?;
    if let Some(name) = &a.name {
        let update = dicer_types::node::VmTagUpdate {
            name: Some(name.clone()),
            ..Default::default()
        };
        let _: dicer_types::node::VmTags = c
            .patch(&format!("/vm/{}/tags", seg(&r.hostname)), &update)
            .await
            .with_context(|| format!("set name {name} on {}", r.hostname))?;
    }
    if a.json {
        print_json(&r)?;
    } else if a.quiet {
        println!("{}", r.hostname);
    } else {
        println!("Forked {} from {}", r.hostname, a.commit);
    }
    Ok(0)
}
