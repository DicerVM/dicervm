//! `dicer proxy`: run the egress proxy (`up`) and manage its clients,
//! secrets and allow rules through the daemon's `/proxy/v1` API.

use super::{
    client::{Client, seg},
    output::{print_json, table},
};
use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use dicer_proxy::{Mode, netdev::Bind};
use dicerd::ca::{Ca, ca_dir};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum ProxyCmd {
    /// Run the egress proxy (as root, next to the daemon).
    Up(UpArgs),
    /// Manage proxy clients (one per VM or workload).
    #[command(subcommand)]
    Client(ClientCmd),
    /// Allow a client to reach a host.
    Allow(AllowArgs),
    /// List a client's allow rules in match order.
    Rules(RulesArgs),
    /// Remove a client's allow rules for a host.
    Revoke(RevokeArgs),
    /// Manage upstream credentials the proxy injects.
    #[command(subcommand, visible_alias = "secrets")]
    Secret(SecretCmd),
    /// Log in on this host and print credentials to adopt with
    /// `secret create --value-file` (no daemon needed).
    #[command(subcommand)]
    Oauth(OauthCmd),
}

#[derive(Subcommand)]
pub enum OauthCmd {
    /// xAI (Grok): browser login with PKCE and a callback on 127.0.0.1;
    /// prints JSON for `--type oauth-xai`.
    Xai(XaiArgs),
    /// GitHub App user token through the device flow; prints JSON for
    /// `--type github-app-user`.
    GithubAppUser(GithubAppUserArgs),
}

#[derive(Args)]
pub struct XaiArgs {
    /// Port of the local callback server (http://127.0.0.1:PORT/callback).
    #[arg(long, default_value_t = 56121)]
    pub port: u16,
    /// OAuth client id (default: the public Grok CLI client).
    #[arg(long, default_value = dicer_proxy::oauth::xai::CLIENT_ID)]
    pub client_id: String,
    /// OIDC issuer; endpoints come from its discovery document.
    #[arg(long, default_value = dicer_proxy::oauth::xai::ISSUER)]
    pub issuer: String,
    #[arg(long, default_value = dicer_proxy::oauth::xai::SCOPE)]
    pub scope: String,
}

#[derive(Args)]
pub struct GithubAppUserArgs {
    /// The GitHub App's client id (device flow must be enabled).
    #[arg(long)]
    pub client_id: String,
    /// GitHub, or a GitHub Enterprise Server URL.
    #[arg(long, default_value = "https://github.com")]
    pub github_url: String,
    /// OAuth scope (GitHub Apps normally use none).
    #[arg(long)]
    pub scope: Option<String>,
}

#[derive(Args)]
pub struct UpArgs {
    /// Host group whose CA issues the proxy's certificates
    /// (<state-dir>/ca/<group>/ca.{crt,key}).
    #[arg(long, short = 'g')]
    pub hostgroup: String,
    /// Address to listen on, or ADDRESS/PREFIX. An address no interface has
    /// is added to a dummy interface named after it.
    #[arg(long, default_value = "192.168.222.1")]
    pub bind: Bind,
    /// Destination range the proxy never connects to (repeatable).
    #[arg(long = "deny-cidr", value_name = "CIDR")]
    pub deny_cidr: Vec<ipnet::IpNet>,
    /// strict: refuse unknown CONNECTs at once; audit: log the first
    /// request of unknown HTTPS destinations, then refuse it.
    #[arg(long, default_value = "strict")]
    pub mode: Mode,
    /// Log every stage of each connection.
    #[arg(long)]
    pub trace: bool,
    #[arg(long, default_value_t = 3128)]
    pub http_port: u16,
    #[arg(long, default_value_t = 3129)]
    pub https_port: u16,
    /// The daemon's state directory; proxy state goes in its proxy/.
    #[arg(long, default_value = "/var/lib/dicer")]
    pub state_dir: PathBuf,
    /// Master key for the sealed state (created 0600 when missing).
    /// Default: <state-dir>/proxy/mk.
    #[arg(long)]
    pub seal_key_file: Option<PathBuf>,
    /// Extra DNS name or IP for the proxy's TLS certificate (repeatable).
    #[arg(long)]
    pub san: Vec<String>,
}

#[derive(Subcommand)]
pub enum ClientCmd {
    /// Create a client and print its token. `--token T` sets the token
    /// instead of generating one (the API token then comes from
    /// --token-file or the environment).
    #[command(visible_alias = "add")]
    Create {
        name: String,
        #[arg(skip)]
        token: Option<String>,
    },
    /// List clients.
    #[command(visible_alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
    },
    /// Delete a client, its token and its rules.
    #[command(visible_aliases = ["rm", "remove"])]
    Delete { name: String },
}

#[derive(Args)]
pub struct AllowArgs {
    pub client: String,
    /// Exact host, *.suffix, or * for any host.
    #[arg(long)]
    pub host: String,
    /// Secret to inject into matching requests.
    #[arg(long)]
    pub secret: Option<String>,
    /// Allowed method (repeatable; default any).
    #[arg(long = "method")]
    pub methods: Vec<String>,
    /// Allowed path: exact, *, or PREFIX/* (repeatable; default any).
    #[arg(long = "path")]
    pub paths: Vec<String>,
    /// Upstream port (repeatable; default 80 and 443).
    #[arg(long = "port")]
    pub ports: Vec<u16>,
    /// Remove the rule after this long (Go duration, e.g. 1h, 30m).
    #[arg(long)]
    pub ttl: Option<String>,
    /// Splice TCP without inspecting TLS (no secret, method or path).
    #[arg(long)]
    pub passthrough: bool,
}

#[derive(Args)]
pub struct RulesArgs {
    pub client: String,
    #[arg(long)]
    pub json: bool,
}

#[derive(Args)]
pub struct RevokeArgs {
    pub client: String,
    #[arg(long)]
    pub host: String,
    /// With any of the filters below only the rule created with the same
    /// flags is removed; without, every rule for the host.
    #[arg(long = "method")]
    pub methods: Vec<String>,
    #[arg(long = "path")]
    pub paths: Vec<String>,
    #[arg(long = "port")]
    pub ports: Vec<u16>,
    #[arg(long)]
    pub passthrough: bool,
}

#[derive(Subcommand)]
pub enum SecretCmd {
    /// Store a credential for a host.
    #[command(visible_alias = "add")]
    Create(SecretArgs),
    /// List secrets (values are never shown).
    #[command(visible_alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
    },
    /// Delete a secret. Rules naming it stop matching.
    #[command(visible_aliases = ["rm", "remove"])]
    Delete { name: String },
}

#[derive(Args)]
pub struct SecretArgs {
    pub name: String,
    /// Host the secret may be sent to (exact, *.suffix or *).
    #[arg(long)]
    pub host: String,
    /// bearer (default), basic (value user:pass), oauth-claude,
    /// oauth-codex, oauth-github-copilot, oauth-xai, oauth-client-creds,
    /// github-app-user or github-app. The adopted types take the JSON
    /// (github-app: YAML or JSON) documented in docs/proxy.md.
    #[arg(long = "type", default_value = "bearer")]
    pub kind: String,
    #[arg(long, conflicts_with = "value_file")]
    pub value: Option<String>,
    /// Read the value from a file (trailing whitespace is removed).
    #[arg(long)]
    pub value_file: Option<PathBuf>,
    /// Replace an existing secret of the same name.
    #[arg(long)]
    pub force: bool,
}

#[derive(Serialize, Deserialize)]
struct ClientInfo {
    name: String,
    created_at: String,
}

#[derive(Serialize, Deserialize)]
struct Created {
    name: String,
    token: String,
}

#[derive(Serialize, Deserialize)]
struct SecretInfo {
    name: String,
    host: String,
    #[serde(rename = "type", default)]
    kind: String,
    created_at: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    adopted_at: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    refreshed_at: Option<String>,
}

#[derive(Serialize, Deserialize)]
struct Rule {
    host: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    secret: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    methods: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    paths: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    ports: Vec<u16>,
    #[serde(default)]
    expires: Option<String>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    passthrough: bool,
}

const ZERO_TIME: &str = "0001-01-01T00:00:00Z";

fn expires(e: &Option<String>) -> Option<&str> {
    e.as_deref().filter(|e| !e.is_empty() && *e != ZERO_TIME)
}

fn or_any(v: &[String]) -> String {
    if v.is_empty() {
        "*".into()
    } else {
        v.join(",")
    }
}

async fn send_json(
    c: &Client,
    method: Method,
    path: &str,
    body: serde_json::Value,
) -> anyhow::Result<reqwest::Response> {
    c.send(c.request(method, path).json(&body)).await
}

pub async fn run(c: &Client, cmd: ProxyCmd) -> anyhow::Result<i32> {
    match cmd {
        ProxyCmd::Up(_) | ProxyCmd::Oauth(_) => unreachable!("handled before connecting"),
        ProxyCmd::Client(ClientCmd::Create { name, token }) => {
            let mut body = json!({ "name": name });
            if let Some(t) = token {
                body["token"] = json!(t);
            }
            let res = send_json(c, Method::POST, "/proxy/v1/clients", body).await?;
            let created: Created = super::client::json(res).await?;
            println!("{}", created.token);
        }
        ProxyCmd::Client(ClientCmd::List { json }) => {
            let list: Vec<ClientInfo> = c.get("/proxy/v1/clients").await?;
            if json {
                print_json(&list)?;
            } else {
                let rows: Vec<Vec<String>> = list
                    .iter()
                    .map(|x| vec![x.name.clone(), x.created_at.clone()])
                    .collect();
                table(&["NAME", "CREATED"], &rows);
            }
        }
        ProxyCmd::Client(ClientCmd::Delete { name }) => {
            c.send(c.request(Method::DELETE, &format!("/proxy/v1/clients/{}", seg(&name))))
                .await?;
            println!("Client {name} deleted");
        }
        ProxyCmd::Allow(a) => {
            let ttl = match &a.ttl {
                Some(t) => dicer_types::parse_go_duration(t)
                    .map_err(|e| anyhow::anyhow!("--ttl: {e}"))?
                    .as_secs(),
                None => 0,
            };
            if a.ttl.is_some() && ttl == 0 {
                bail!("--ttl must be at least 1s");
            }
            let mut body = json!({ "client": a.client, "host": a.host });
            if let Some(s) = &a.secret {
                body["secret"] = json!(s);
            }
            if !a.methods.is_empty() {
                body["methods"] = json!(a.methods);
            }
            if !a.paths.is_empty() {
                body["paths"] = json!(a.paths);
            }
            if !a.ports.is_empty() {
                body["ports"] = json!(a.ports);
            }
            if ttl > 0 {
                body["ttl_seconds"] = json!(ttl);
            }
            if a.passthrough {
                body["passthrough"] = json!(true);
            }
            let res = send_json(c, Method::POST, "/proxy/v1/allows", body).await?;
            let rule: Rule = super::client::json(res).await?;
            match expires(&rule.expires) {
                Some(e) => println!("Allowed {} to reach {} until {e}", a.client, rule.host),
                None => println!("Allowed {} to reach {}", a.client, rule.host),
            }
        }
        ProxyCmd::Rules(a) => {
            let rules: Vec<Rule> = c
                .get(&format!("/proxy/v1/clients/{}", seg(&a.client)))
                .await?;
            if a.json {
                print_json(&rules)?;
            } else {
                let rows: Vec<Vec<String>> = rules
                    .iter()
                    .map(|r| {
                        vec![
                            r.host.clone(),
                            if r.ports.is_empty() {
                                "80,443".into()
                            } else {
                                r.ports
                                    .iter()
                                    .map(u16::to_string)
                                    .collect::<Vec<_>>()
                                    .join(",")
                            },
                            or_any(&r.methods),
                            or_any(&r.paths),
                            r.secret.clone().unwrap_or_else(|| "-".into()),
                            if r.passthrough {
                                "passthrough"
                            } else {
                                "inspect"
                            }
                            .into(),
                            expires(&r.expires).unwrap_or("-").to_string(),
                        ]
                    })
                    .collect();
                table(
                    &[
                        "HOST", "PORTS", "METHODS", "PATHS", "SECRET", "MODE", "EXPIRES",
                    ],
                    &rows,
                );
            }
        }
        ProxyCmd::Revoke(a) => {
            let tuple = !a.methods.is_empty()
                || !a.paths.is_empty()
                || !a.ports.is_empty()
                || a.passthrough;
            if tuple {
                let mut body = json!({ "client": a.client, "host": a.host });
                if !a.methods.is_empty() {
                    body["methods"] = json!(a.methods);
                }
                if !a.paths.is_empty() {
                    body["paths"] = json!(a.paths);
                }
                if !a.ports.is_empty() {
                    body["ports"] = json!(a.ports);
                }
                if a.passthrough {
                    body["passthrough"] = json!(true);
                }
                send_json(c, Method::POST, "/proxy/v1/allows/revoke", body).await?;
                println!("Revoked one rule of {} for {}", a.client, a.host);
            } else {
                c.send(c.request(
                    Method::DELETE,
                    &format!("/proxy/v1/allows/{}/{}", seg(&a.client), seg(&a.host)),
                ))
                .await?;
                println!("Revoked every rule of {} for {}", a.client, a.host);
            }
        }
        ProxyCmd::Secret(SecretCmd::Create(a)) => {
            let (value, source) = match (&a.value, &a.value_file) {
                (Some(v), _) => (v.clone(), None),
                (None, Some(f)) => {
                    let v = std::fs::read_to_string(f)
                        .with_context(|| format!("read {}", f.display()))?;
                    let abs = std::path::absolute(f).unwrap_or_else(|_| f.clone());
                    (v.trim_end().to_string(), Some(abs.display().to_string()))
                }
                (None, None) => bail!("give the value with --value or --value-file"),
            };
            if value.is_empty() {
                bail!("the secret value is empty");
            }
            let mut body =
                json!({ "name": a.name, "host": a.host, "type": a.kind, "value": value });
            if let Some(s) = source {
                body["source_file"] = json!(s);
            }
            if a.force {
                body["force"] = json!(true);
            }
            send_json(c, Method::POST, "/proxy/v1/secrets", body).await?;
            println!("Secret {} stored", a.name);
        }
        ProxyCmd::Secret(SecretCmd::List { json }) => {
            let list: Vec<SecretInfo> = c.get("/proxy/v1/secrets").await?;
            if json {
                print_json(&list)?;
            } else {
                let rows: Vec<Vec<String>> = list
                    .iter()
                    .map(|s| {
                        vec![
                            s.name.clone(),
                            if s.kind.is_empty() {
                                "bearer".into()
                            } else {
                                s.kind.clone()
                            },
                            s.host.clone(),
                            s.created_at.clone(),
                            expires(&s.refreshed_at).unwrap_or("-").to_string(),
                        ]
                    })
                    .collect();
                table(&["NAME", "TYPE", "HOST", "CREATED", "REFRESHED"], &rows);
            }
        }
        ProxyCmd::Secret(SecretCmd::Delete { name }) => {
            c.send(c.request(Method::DELETE, &format!("/proxy/v1/secrets/{}", seg(&name))))
                .await?;
            println!("Secret {name} deleted");
        }
    }
    Ok(0)
}

/// `dicer proxy oauth ...`: runs a login on this host and prints the
/// adoptable JSON on stdout. Prompts go to stderr.
pub async fn oauth(cmd: OauthCmd) -> anyhow::Result<i32> {
    let out = match cmd {
        OauthCmd::Xai(a) => {
            let (tx, rx) = tokio::sync::mpsc::channel(4);
            // A detached thread: the process exits without waiting for it.
            std::thread::spawn(move || {
                for line in std::io::stdin().lines() {
                    let Ok(line) = line else { break };
                    if tx.blocking_send(line).is_err() {
                        break;
                    }
                }
            });
            let o = dicer_proxy::login::XaiLogin {
                port: a.port,
                client_id: a.client_id,
                issuer: a.issuer,
                scope: a.scope,
            };
            let port = o.port;
            dicer_proxy::login::xai(&o, rx, |url| {
                eprintln!("Open this URL in a browser to log in to xAI:\n\n  {url}\n");
                eprintln!(
                    "Waiting for the redirect to http://127.0.0.1:{port}/callback. If it cannot reach this host, paste the code or the full redirect URL here and press Enter."
                );
            })
            .await?
        }
        OauthCmd::GithubAppUser(a) => {
            let o = dicer_proxy::login::DeviceLogin {
                client_id: a.client_id,
                github_url: a.github_url,
                scope: a.scope,
            };
            dicer_proxy::login::github_app_user(&o, |uri, code| {
                eprintln!("Open {uri} and enter the code {code}");
                eprintln!("Waiting for the login to be approved...");
            })
            .await?
        }
    };
    eprintln!("Logged in. Adopt the JSON below with `dicer proxy secret create --value-file`.");
    print_json(&out)?;
    Ok(0)
}

/// `dicer proxy up`: runs until SIGINT or SIGTERM.
pub async fn up(a: UpArgs) -> anyhow::Result<i32> {
    let filter = if a.trace {
        "info,dicer_proxy=debug"
    } else {
        "info"
    };
    let _ = tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| filter.into()),
        )
        .with_target(false)
        .try_init();
    if a.hostgroup.is_empty()
        || !a
            .hostgroup
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-')
    {
        bail!("invalid host group name {:?}", a.hostgroup);
    }
    let dir = ca_dir(&a.state_dir, &a.hostgroup);
    let ca = Ca::load(&dir)?.with_context(|| {
        format!(
            "no CA for host group {g} in {d}; run `dicer ca init --hostgroup {g}` (with the same --state-dir) or start the daemon with `ca: {{generate: true}}`",
            g = a.hostgroup,
            d = dir.display()
        )
    })?;
    dicer_proxy::netdev::ensure_bind(a.bind).await?;
    let proxy_dir = a.state_dir.join("proxy");
    let running = dicer_proxy::start(dicer_proxy::Config {
        seal_key_file: a.seal_key_file.unwrap_or_else(|| proxy_dir.join("mk")),
        dir: proxy_dir,
        ca_cert_pem: ca.cert_pem,
        ca_key_pem: ca.key_pem,
        bind: a.bind.ip,
        http_port: a.http_port,
        https_port: a.https_port,
        sans: a.san,
        deny_cidrs: a.deny_cidr,
        mode: a.mode,
        hostgroup: a.hostgroup.clone(),
        upstream_roots: None,
    })
    .await?;
    let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = term.recv() => {}
    }
    tracing::info!("shutting down");
    running.shutdown().await;
    Ok(0)
}
