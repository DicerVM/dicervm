//! VM listing, creation, lifecycle, readiness and tags.

use super::{
    client::{Client, query, seg, status_of},
    output::{age, bare_ip, dbytes, ibytes, print_json, table},
};
use anyhow::{Context, bail};
use clap::{ArgAction, Args, Subcommand};
use dicer_types::{
    node::{
        AgentHealth, CreateNodeRequest, CreateNodeResponse, DeleteResponse, HostGroup,
        LogsResponse, NetworkPolicyOverride, Node, NodeStatus, VmDescription, VmTagUpdate, VmTags,
    },
    parse_go_duration,
    server::Info,
    stats::NodeStat,
};
use std::time::{Duration, Instant};

#[derive(Args)]
pub struct HostArg {
    /// VM hostname or name.
    pub host: String,
}

#[derive(Args)]
pub struct HostJson {
    /// VM hostname or name.
    pub host: String,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct ListArgs {
    /// Only VMs with this exact tag.
    #[arg(long, conflicts_with = "tag_prefix")]
    pub tag: Option<String>,
    /// Only VMs with a tag starting with this prefix.
    #[arg(long)]
    pub tag_prefix: Option<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct LogsArgs {
    /// VM hostname or name.
    pub host: String,
    /// Number of lines from the end; 0 prints the whole log.
    #[arg(long, short = 'n', default_value_t = 20)]
    pub lines: i64,
}

#[derive(Args)]
pub struct TopArgs {
    /// Only this VM.
    pub host: Option<String>,
    /// Print the raw stats as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct AddArgs {
    /// Host group. Optional when the daemon has exactly one.
    pub group: Option<String>,
    /// Friendly name, stored as the `name=<value>` tag.
    #[arg(long, short = 'n')]
    pub name: Option<String>,
    /// vCPUs (at most the host group's).
    #[arg(long, alias = "cpu")]
    pub cpus: Option<i64>,
    /// RAM in GiB (at most the host group's).
    #[arg(long, conflicts_with_all = ["ram_mb", "ram_bytes"])]
    pub ram_gb: Option<f64>,
    /// RAM in MiB.
    #[arg(long, conflicts_with = "ram_bytes")]
    pub ram_mb: Option<i64>,
    /// RAM in bytes.
    #[arg(long)]
    pub ram_bytes: Option<i64>,
    /// Tag as key=value (repeatable).
    #[arg(long = "tag", short = 't')]
    pub tags: Vec<String>,
    /// Keep the VM across daemon restarts and shutdowns (default true).
    #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub persistent: bool,
    /// Ephemeral VM: removed when it stops (same as --persistent=false).
    #[arg(long)]
    pub rm: bool,
    /// Userdata script to run on first boot.
    #[arg(long, conflicts_with = "userdata_file")]
    pub userdata: Option<String>,
    /// File holding the userdata script.
    #[arg(long)]
    pub userdata_file: Option<std::path::PathBuf>,
    /// SSH public key for the default user (repeatable).
    #[arg(long = "ssh-key")]
    pub ssh_keys: Vec<String>,
    /// Import SSH keys from this GitHub user.
    #[arg(long)]
    pub import_user: Option<String>,
    /// Secrets this VM may read (repeatable or comma-separated).
    #[arg(long = "secret", alias = "secrets", value_delimiter = ',')]
    pub secrets: Vec<String>,
    /// Static IP address.
    #[arg(long)]
    pub ip: Option<String>,
    /// Network mode: `none` for no NIC; empty uses the host group's.
    #[arg(long)]
    pub network: Option<String>,
    /// Egress allow rule, CIDR (repeatable; isolated networking).
    #[arg(long)]
    pub allow: Vec<String>,
    /// Egress drop rule, CIDR (repeatable; isolated networking).
    #[arg(long)]
    pub drop: Vec<String>,
    /// Wait until the guest agent is ready.
    #[arg(long)]
    pub wait: bool,
    /// Wait until userdata has finished.
    #[arg(long)]
    pub wait_userdata: bool,
    /// How long to wait (Go duration, e.g. 60s, 5m).
    #[arg(long)]
    pub timeout: Option<String>,
    /// Open a shell once the VM is ready.
    #[arg(long)]
    pub shell: bool,
    /// Print the API response as JSON.
    #[arg(long)]
    pub json: bool,
    /// Print only the hostname.
    #[arg(long, short = 'q')]
    pub quiet: bool,
}

#[derive(Args)]
pub struct DeleteArgs {
    /// VM hostname or name.
    pub host: String,
    /// Host group; looked up when omitted.
    pub group: Option<String>,
    /// Skip the graceful guest shutdown.
    #[arg(long)]
    pub force: bool,
}

#[derive(Args)]
pub struct ShutdownArgs {
    /// VM hostname or name.
    pub host: String,
    /// Reboot instead of shutting down.
    #[arg(long)]
    pub reboot: bool,
    /// Stop the VMM directly, without a guest shutdown.
    #[arg(long)]
    pub force: bool,
}

#[derive(Args)]
pub struct RestoreArgs {
    /// VM hostname or name.
    pub host: String,
    /// Wait until the guest agent answers.
    #[arg(long)]
    pub wait: bool,
    /// How long to wait (Go duration).
    #[arg(long)]
    pub timeout: Option<String>,
}

#[derive(Args)]
pub struct RelaunchArgs {
    /// VM hostname or name.
    pub host: String,
    /// Wait until the guest agent is ready.
    #[arg(long)]
    pub wait: bool,
    /// How long to wait (Go duration).
    #[arg(long, default_value = "5m")]
    pub timeout: String,
    /// Print the API response as JSON.
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct ReadyArgs {
    /// VM hostname or name.
    pub host: String,
    /// Wait for the guest agent (default).
    #[arg(long)]
    pub agent: bool,
    /// Wait for userdata to finish.
    #[arg(long)]
    pub userdata: bool,
    /// Give up after this long (Go duration).
    #[arg(long, default_value = "5m")]
    pub timeout: String,
    /// Polling interval (Go duration).
    #[arg(long, default_value = "100ms")]
    pub interval: String,
}

#[derive(Subcommand)]
pub enum TagCmd {
    /// List a VM's tags.
    #[command(visible_alias = "ls")]
    List(HostJson),
    /// Add tags.
    Add(TagArgs),
    /// Remove tags.
    #[command(visible_alias = "rm")]
    Remove(TagArgs),
    /// Replace all tags except `name=`; no tags clears them.
    Replace(TagArgs),
    /// Set the friendly name (the `name=` tag); an empty name removes it.
    Name {
        /// VM hostname or name.
        host: String,
        /// New name.
        name: String,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
}

#[derive(Args)]
pub struct TagArgs {
    /// VM hostname or name.
    pub host: String,
    /// Tags, as positional arguments.
    pub tags: Vec<String>,
    /// Tag (repeatable).
    #[arg(long = "tag", short = 't')]
    pub tag_flags: Vec<String>,
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
}

fn dur(s: &str) -> anyhow::Result<Duration> {
    Ok(parse_go_duration(s)?)
}

pub async fn info(c: &Client, json: bool) -> anyhow::Result<i32> {
    let server: Info = c.get("/info").await?;
    if json {
        print_json(&serde_json::json!({
            "client": {"version": env!("CARGO_PKG_VERSION")},
            "server": server,
        }))?;
        return Ok(0);
    }
    println!("Client:");
    println!("  Version:    {}", env!("CARGO_PKG_VERSION"));
    println!("Server:");
    println!("  Version:    {}", server.version);
    if !server.git_commit.is_empty() {
        println!("  Git commit: {}", server.git_commit);
    }
    println!("  Platform:   {}/{}", server.platform, server.arch);
    Ok(0)
}

pub async fn version(c: &Client) -> anyhow::Result<i32> {
    println!("Client version: {}", env!("CARGO_PKG_VERSION"));
    if let Ok(Ok(server)) =
        tokio::time::timeout(Duration::from_secs(3), c.get::<Info>("/info")).await
    {
        println!("Server version: {}", server.version);
    }
    Ok(0)
}

pub(super) fn name_of(n: &Node) -> String {
    n.tags
        .iter()
        .find_map(|t| t.strip_prefix("name="))
        .unwrap_or_default()
        .to_string()
}

pub(super) fn status_str(s: Option<NodeStatus>) -> String {
    format!("{:?}", s.unwrap_or_default())
}

pub async fn list(c: &Client, a: &ListArgs) -> anyhow::Result<i32> {
    let q = query(
        a.tag
            .as_deref()
            .map(|t| ("tag", t))
            .into_iter()
            .chain(a.tag_prefix.as_deref().map(|t| ("tag_prefix", t))),
    );
    let nodes: Vec<Node> = c.get(&format!("/nodes{q}")).await?;
    if a.json {
        print_json(&nodes)?;
        return Ok(0);
    }
    let now = chrono::Utc::now();
    let rows: Vec<Vec<String>> = nodes
        .iter()
        .map(|n| {
            vec![
                age(now - n.created_at),
                name_of(n),
                n.hostname.clone(),
                status_str(n.status),
                bare_ip(&n.ip).to_string(),
                ibytes(n.ram_bytes.max(0) as u64),
                n.cpus.to_string(),
                if n.persistent { "yes" } else { "no" }.into(),
                n.tags
                    .iter()
                    .filter(|t| !t.starts_with("name="))
                    .cloned()
                    .collect::<Vec<_>>()
                    .join(","),
            ]
        })
        .collect();
    table(
        &[
            "AGE", "NAME", "HOSTNAME", "STATUS", "IP", "RAM", "CPU", "PERSIST", "TAGS",
        ],
        &rows,
    );
    Ok(0)
}

pub async fn groups(c: &Client, json: bool) -> anyhow::Result<i32> {
    let groups: Vec<HostGroup> = c.get("/hostgroup").await?;
    if json {
        print_json(&groups)?;
        return Ok(0);
    }
    let rows: Vec<Vec<String>> = groups
        .iter()
        .map(|g| {
            vec![
                g.name.clone(),
                g.count.to_string(),
                if g.max_count > 0 {
                    g.max_count.to_string()
                } else {
                    "-".into()
                },
                g.cpus.to_string(),
                ibytes(g.ram_bytes.max(0) as u64),
                g.arch.clone(),
            ]
        })
        .collect();
    table(&["NAME", "COUNT", "MAX", "CPUS", "RAM", "ARCH"], &rows);
    Ok(0)
}

pub async fn describe(c: &Client, a: &HostJson) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let d: VmDescription = c.get(&format!("/vm/{}", seg(&host))).await?;
    if a.json {
        print_json(&d)?;
        return Ok(0);
    }
    let n = &d.node;
    let kv = |k: &str, v: &str| {
        if !v.is_empty() {
            println!("{:<18}{v}", format!("{k}:"));
        }
    };
    kv("Hostname", &n.hostname);
    kv("Name", &name_of(n));
    kv("Host group", &n.host_group);
    kv("Status", &status_str(n.status));
    kv("IP", &n.ip);
    kv("CPUs", &n.cpus.to_string());
    kv("RAM", &ibytes(n.ram_bytes.max(0) as u64));
    kv("Arch", &n.arch);
    kv("Persistent", if n.persistent { "yes" } else { "no" });
    kv("Created", &n.created_at.to_rfc3339());
    if let Some(t) = n.last_agent_call {
        kv("Last agent call", &t.to_rfc3339());
    }
    kv("Tags", &n.tags.join(", "));
    kv("Image", &d.image);
    kv("Storage", &d.storage);
    kv("Commit", &d.commit_id);
    kv("Parent commit", &d.parent_commit_id);
    let mode = if d.network.mode.is_empty() {
        "default"
    } else {
        &d.network.mode
    };
    kv("Network", mode);
    kv("Allow", &d.network.effective.allow.join(", "));
    kv("Drop", &d.network.effective.drop.join(", "));
    kv("Agent conns", &d.open_agent_connections.to_string());
    if let Some(bg) = &d.bg_execs {
        kv("Background execs", &bg.len().to_string());
        for b in bg {
            println!("  {}  pid {}  {}  {}", b.exec_id, b.pid, b.state, b.command);
        }
    }
    Ok(0)
}

fn fmt_uptime(d: Duration) -> String {
    age(chrono::Duration::seconds(d.as_secs() as i64))
}

pub async fn health(c: &Client, a: &HostJson) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let h: AgentHealth = c.get(&format!("/vm/{}/health", seg(&host))).await?;
    if a.json {
        print_json(&h)?;
        return Ok(0);
    }
    println!("Hostname:       {}", h.hostname);
    println!("Agent version:  {}", h.agent_version);
    println!("Agent uptime:   {}", fmt_uptime(h.agent_uptime));
    println!("System uptime:  {}", fmt_uptime(h.system_uptime));
    let ud = match (h.userdata_ran, h.userdata_exit_code) {
        (false, _) => "not run".to_string(),
        (true, Some(c)) => format!("ran (exit code {c})"),
        (true, None) => "ran".to_string(),
    };
    println!("Userdata:       {ud}");
    if !h.ip.is_empty() {
        println!("IP:             {}", h.ip);
    }
    Ok(0)
}

pub async fn logs(c: &Client, a: &LogsArgs) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let l: LogsResponse = c
        .get(&format!("/vm/{}/logs?lines={}", seg(&host), a.lines))
        .await?;
    print!("{}", l.content);
    if !l.content.is_empty() && !l.content.ends_with('\n') {
        println!();
    }
    Ok(0)
}

async fn stats(c: &Client, host: Option<&str>) -> anyhow::Result<Vec<NodeStat>> {
    match host {
        Some(h) => c.get(&format!("/node/{}/stats", seg(h))).await,
        None => c.get("/nodes/stats").await,
    }
}

pub async fn top(c: &Client, a: &TopArgs) -> anyhow::Result<i32> {
    let host = match &a.host {
        Some(h) => Some(c.resolve(h).await?),
        None => None,
    };
    let first = stats(c, host.as_deref()).await?;
    if a.json {
        print_json(&first)?;
        return Ok(0);
    }
    // Rates need two samples.
    let t0 = Instant::now();
    tokio::time::sleep(Duration::from_secs(1)).await;
    let second = stats(c, host.as_deref()).await?;
    let secs = t0.elapsed().as_secs_f64().max(0.001);
    let nodes: Vec<Node> = c.nodes(None).await.unwrap_or_default();
    let rows: Vec<Vec<String>> = second
        .iter()
        .map(|s| {
            let cpus = nodes
                .iter()
                .find(|n| n.hostname == s.hostname)
                .map(|n| n.cpus.to_string());
            let Some(snap) = &s.snapshot else {
                let mut r = vec![s.hostname.clone(), bare_ip(&s.ip).to_string()];
                r.extend(std::iter::repeat_n("-".to_string(), 13));
                return r;
            };
            let prev = first
                .iter()
                .find(|p| p.hostname == s.hostname)
                .and_then(|p| p.snapshot.clone())
                .unwrap_or_else(|| snap.clone());
            let rate =
                |now: f64, before: f64| format!("{}/s", dbytes(((now - before) / secs).max(0.0)));
            vec![
                s.hostname.clone(),
                bare_ip(&s.ip).to_string(),
                cpus.unwrap_or_else(|| snap.total_cpus.to_string()),
                format!("{:.2}", snap.load_avg1),
                format!("{:.2}", snap.load_avg5),
                format!("{:.2}", snap.load_avg15),
                dbytes(snap.memory_used as f64),
                dbytes(snap.memory_available as f64),
                format!("{:.1}", snap.disk_space_used_percent),
                dbytes(snap.disk_space_free as f64),
                rate(snap.network_read_total, prev.network_read_total),
                rate(snap.network_write_total, prev.network_write_total),
                rate(snap.disk_read_total, prev.disk_read_total),
                rate(snap.disk_write_total, prev.disk_write_total),
                snap.uptime.clone(),
            ]
        })
        .collect();
    table(
        &[
            "HOST",
            "IP",
            "CPU",
            "L1",
            "L5",
            "L15",
            "MEM_USED",
            "MEM_FREE",
            "DISK_USED%",
            "DISK_FREE",
            "NET_RX/s",
            "NET_TX/s",
            "DR/s",
            "DW/s",
            "UP",
        ],
        &rows,
    );
    Ok(0)
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 63
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !name.starts_with('-')
        && !name.ends_with('-')
}

/// Check a requested friendly name before creating a VM.
pub async fn check_new_name(c: &Client, name: &str, tags: &[String]) -> anyhow::Result<()> {
    if !valid_name(name) {
        bail!("invalid name {name:?}: use a lowercase DNS label of at most 63 characters");
    }
    if tags.iter().any(|t| t.starts_with("name=")) {
        bail!("use either --name or --tag name=..., not both");
    }
    let nodes = c.nodes(None).await?;
    if let Some(n) = nodes
        .iter()
        .find(|n| n.hostname == name || n.tags.iter().any(|t| t == &format!("name={name}")))
    {
        bail!("name {name} is already used by VM {}", n.hostname);
    }
    Ok(())
}

pub(super) async fn default_group(c: &Client) -> anyhow::Result<String> {
    let groups: Vec<HostGroup> = c.get("/hostgroup").await?;
    match groups.as_slice() {
        [g] => Ok(g.name.clone()),
        [] => bail!("the daemon has no host groups"),
        _ => bail!(
            "several host groups exist ({}); pass one",
            groups
                .iter()
                .map(|g| g.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

pub async fn add(c: &Client, a: &AddArgs) -> anyhow::Result<i32> {
    let group = match &a.group {
        Some(g) => g.clone(),
        None => default_group(c).await?,
    };
    let mut tags = a.tags.clone();
    if let Some(name) = &a.name {
        check_new_name(c, name, &tags).await?;
        tags.insert(0, format!("name={name}"));
    }
    let userdata = match (&a.userdata, &a.userdata_file) {
        (Some(u), _) => u.clone(),
        (None, Some(f)) => std::fs::read_to_string(f)
            .with_context(|| format!("read userdata file {}", f.display()))?,
        (None, None) => String::new(),
    };
    let ram_bytes = match (a.ram_gb, a.ram_mb, a.ram_bytes) {
        (Some(gb), _, _) => (gb * (1u64 << 30) as f64) as i64,
        (_, Some(mb), _) => mb << 20,
        (_, _, Some(b)) => b,
        _ => 0,
    };
    let network = if a.network.is_some() || !a.allow.is_empty() || !a.drop.is_empty() {
        Some(NetworkPolicyOverride {
            mode: a.network.clone().unwrap_or_default(),
            allow: (!a.allow.is_empty()).then(|| a.allow.clone()),
            drop: (!a.drop.is_empty()).then(|| a.drop.clone()),
        })
    } else {
        None
    };
    let req = CreateNodeRequest {
        ram_bytes,
        cpus: a.cpus.unwrap_or(0),
        persistent: a.persistent && !a.rm,
        import_user: a.import_user.clone().unwrap_or_default(),
        ssh_keys: a.ssh_keys.clone(),
        userdata,
        ip: a.ip.clone().unwrap_or_default(),
        tags,
        secrets: a
            .secrets
            .iter()
            .filter(|s| !s.is_empty())
            .cloned()
            .collect(),
        network,
        ..Default::default()
    };
    let wait = if a.wait_userdata {
        Some("userdata")
    } else if a.wait || a.shell {
        Some("agent")
    } else {
        None
    };
    let mut q: Vec<(&str, &str)> = vec![];
    if let Some(w) = wait {
        q.push(("wait", w));
        if let Some(t) = &a.timeout {
            q.push(("timeout", t));
        }
    }
    let res: CreateNodeResponse = c
        .post(
            &format!("/hostgroup/{}/nodes{}", seg(&group), query(q)),
            Some(&req),
        )
        .await
        .map_err(|e| match status_of(&e) {
            Some(s) if s.as_u16() == 408 => {
                e.context("timed out waiting for the VM; it was removed")
            }
            _ => e,
        })?;
    if a.json {
        print_json(&res)?;
    } else if a.quiet {
        println!("{}", res.hostname);
    } else {
        println!("Hostname: {}", res.hostname);
        if !res.ip.is_empty() {
            println!("IP:       {}", bare_ip(&res.ip));
        }
    }
    if a.shell {
        let args = super::shell::ShellArgs {
            host: res.hostname.clone(),
            uid: None,
            gid: None,
            cwd: None,
            shell: None,
            bootstrap: None,
        };
        return super::shell::run(c, &args).await;
    }
    Ok(0)
}

pub async fn delete(c: &Client, a: &DeleteArgs) -> anyhow::Result<i32> {
    let (host, group) = match &a.group {
        Some(g) => (c.resolve(&a.host).await?, g.clone()),
        None => {
            let n = c.resolve_node(&a.host).await?;
            (n.hostname, n.host_group)
        }
    };
    let q = if a.force { "?force=true" } else { "" };
    let res: DeleteResponse = c
        .delete(&format!(
            "/hostgroup/{}/nodes/{}{q}",
            seg(&group),
            seg(&host)
        ))
        .await?;
    if !res.error.is_empty() {
        bail!("{}", res.error);
    }
    println!("Deleted VM {host}");
    Ok(0)
}

pub async fn shutdown(c: &Client, a: &ShutdownArgs) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let action = if a.reboot { "reboot" } else { "shutdown" };
    let mut q = vec![("action", action)];
    if a.force {
        q.push(("force", "true"));
    }
    let text = c
        .post_text(&format!("/vm/{}/shutdown{}", seg(&host), query(q)))
        .await?;
    print_ack(&text, &format!("VM {host}: {action} requested"));
    Ok(0)
}

fn print_ack(text: &str, fallback: &str) {
    let t = text.trim();
    if t.is_empty() || t.starts_with('{') {
        println!("{fallback}");
    } else {
        println!("{t}");
    }
}

pub async fn power(c: &Client, reference: &str, action: &str) -> anyhow::Result<i32> {
    let host = c.resolve(reference).await?;
    let text = c.post_text(&format!("/vm/{}/{action}", seg(&host))).await?;
    print_ack(&text, &format!("VM {host}: {action} done"));
    Ok(0)
}

pub async fn restore(c: &Client, a: &RestoreArgs) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let mut q = vec![];
    if a.wait {
        q.push(("wait", "agent"));
        if let Some(t) = &a.timeout {
            q.push(("timeout", t.as_str()));
        }
    }
    c.post_text(&format!("/vm/{}/restore{}", seg(&host), query(q)))
        .await?;
    println!("VM {host} restored");
    Ok(0)
}

pub async fn relaunch(c: &Client, a: &RelaunchArgs) -> anyhow::Result<i32> {
    let host = c.resolve(&a.host).await?;
    let res: CreateNodeResponse = c
        .post::<(), _>(&format!("/vm/{}/relaunch", seg(&host)), None)
        .await?;
    if a.wait {
        wait_ready(
            c,
            &host,
            false,
            dur(&a.timeout)?,
            Duration::from_millis(100),
        )
        .await?;
    }
    if a.json {
        print_json(&res)?;
    } else {
        println!("Relaunched VM {}", res.hostname);
    }
    Ok(0)
}

/// Poll `/vm/{h}/health` until the agent (and optionally userdata) is ready.
pub async fn wait_ready(
    c: &Client,
    host: &str,
    userdata: bool,
    timeout: Duration,
    interval: Duration,
) -> anyhow::Result<AgentHealth> {
    let deadline = Instant::now() + timeout;
    let path = format!("/vm/{}/health", seg(host));
    loop {
        let last_err = match c.get::<AgentHealth>(&path).await {
            Ok(h) if !userdata || h.userdata_ran => return Ok(h),
            Ok(_) => "userdata has not finished".to_string(),
            Err(e) if status_of(&e).is_some_and(|s| s.as_u16() == 404) => return Err(e),
            Err(e) => format!("{e:#}"),
        };
        if Instant::now() >= deadline {
            bail!("timed out after {timeout:?} waiting for {host}: {last_err}");
        }
        tokio::time::sleep(interval).await;
    }
}

pub async fn ready(c: &Client, a: &ReadyArgs) -> anyhow::Result<i32> {
    let timeout = dur(&a.timeout)?;
    let interval = dur(&a.interval)?.max(Duration::from_millis(10));
    // The VM may still be appearing; retry resolution until the deadline.
    let deadline = Instant::now() + timeout;
    let host = loop {
        match c.resolve(&a.host).await {
            Ok(h) => break h,
            Err(e) if Instant::now() >= deadline => return Err(e),
            Err(_) => tokio::time::sleep(interval).await,
        }
    };
    let remaining = deadline.saturating_duration_since(Instant::now());
    let h = wait_ready(c, &host, a.userdata, remaining, interval).await?;
    if a.userdata {
        match h.userdata_exit_code {
            Some(code) if code != 0 => {
                println!("VM {host} is ready (userdata exited with code {code})")
            }
            _ => println!("VM {host} is ready (userdata finished)"),
        }
    } else {
        let _ = a.agent;
        println!("VM {host} is ready");
    }
    Ok(0)
}

fn print_tags(t: &VmTags, json: bool) -> anyhow::Result<()> {
    if json {
        return print_json(t);
    }
    for tag in &t.tags {
        println!("{tag}");
    }
    Ok(())
}

pub async fn tag(c: &Client, cmd: TagCmd) -> anyhow::Result<i32> {
    let (reference, update, json) = match cmd {
        TagCmd::List(a) => {
            let host = c.resolve(&a.host).await?;
            let t: VmTags = c.get(&format!("/vm/{}/tags", seg(&host))).await?;
            print_tags(&t, a.json)?;
            return Ok(0);
        }
        TagCmd::Add(a) => {
            let tags = all_tags(&a);
            if tags.is_empty() {
                bail!("no tags given");
            }
            (
                a.host,
                VmTagUpdate {
                    add: tags,
                    ..Default::default()
                },
                a.json,
            )
        }
        TagCmd::Remove(a) => {
            let tags = all_tags(&a);
            if tags.is_empty() {
                bail!("no tags given");
            }
            (
                a.host,
                VmTagUpdate {
                    remove: tags,
                    ..Default::default()
                },
                a.json,
            )
        }
        TagCmd::Replace(a) => {
            let tags = all_tags(&a);
            (
                a.host,
                VmTagUpdate {
                    replace: Some(tags),
                    ..Default::default()
                },
                a.json,
            )
        }
        TagCmd::Name { host, name, json } => {
            if !name.is_empty() && !valid_name(&name) {
                bail!("invalid name {name:?}: use a lowercase DNS label of at most 63 characters");
            }
            (
                host,
                VmTagUpdate {
                    name: Some(name),
                    ..Default::default()
                },
                json,
            )
        }
    };
    let host = c.resolve(&reference).await?;
    let t: VmTags = c
        .patch(&format!("/vm/{}/tags", seg(&host)), &update)
        .await?;
    print_tags(&t, json)?;
    Ok(0)
}

fn all_tags(a: &TagArgs) -> Vec<String> {
    a.tags.iter().chain(&a.tag_flags).cloned().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert!(valid_name("dev-1"));
        assert!(!valid_name("Dev"));
        assert!(!valid_name("-x"));
        assert!(!valid_name(&"a".repeat(64)));
    }
}
