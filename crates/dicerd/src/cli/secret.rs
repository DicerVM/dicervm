//! `secret create|list|update|remove`.

use super::{
    client::{Client, seg},
    output::{print_json, table},
};
use anyhow::{Context, bail};
use base64::Engine;
use clap::{Args, Subcommand};
use dicer_types::secret::{CreateSecretRequest, Secret, UpdateSecretRequest};
use std::io::{IsTerminal, Read};

#[derive(Subcommand)]
pub enum SecretCmd {
    /// Create a secret from a literal, a file, or stdin.
    #[command(visible_alias = "add")]
    Create(SecretArgs),
    /// List secrets (values are never shown).
    #[command(visible_alias = "ls")]
    List {
        /// Show size, permissions and ownership.
        #[arg(long, short = 'v')]
        verbose: bool,
        /// Print JSON.
        #[arg(long)]
        json: bool,
    },
    /// Replace a secret's value, permissions or ownership.
    Update(SecretArgs),
    /// Remove a secret.
    #[command(visible_aliases = ["rm", "delete"])]
    Remove {
        /// Secret name.
        name: Option<String>,
        /// Secret name (alternative to the positional argument).
        #[arg(long = "name", conflicts_with = "name")]
        name_flag: Option<String>,
    },
}

#[derive(Args)]
pub struct SecretArgs {
    /// Secret name.
    pub name: Option<String>,
    /// Secret name (alternative to the positional argument).
    #[arg(long = "name", conflicts_with = "name")]
    pub name_flag: Option<String>,
    /// Value given on the command line.
    #[arg(long, alias = "value", conflicts_with = "from_file")]
    pub from_literal: Option<String>,
    /// Read the value from this file.
    #[arg(long)]
    pub from_file: Option<std::path::PathBuf>,
    /// Octal file mode in the guest (default 0600).
    #[arg(long)]
    pub permissions: Option<String>,
    /// Owner uid in the guest (default 0).
    #[arg(long)]
    pub uid: Option<u32>,
    /// Owner gid in the guest (default 0).
    #[arg(long)]
    pub gid: Option<u32>,
}

impl SecretArgs {
    fn name(&self) -> anyhow::Result<&str> {
        self.name
            .as_deref()
            .or(self.name_flag.as_deref())
            .context("a secret name is required")
    }

    /// The value from --from-literal, --from-file, or piped stdin.
    fn data(&self) -> anyhow::Result<Option<Vec<u8>>> {
        if let Some(v) = &self.from_literal {
            return Ok(Some(v.as_bytes().to_vec()));
        }
        if let Some(f) = &self.from_file {
            return Ok(Some(
                std::fs::read(f).with_context(|| format!("read {}", f.display()))?,
            ));
        }
        let stdin = std::io::stdin();
        if stdin.is_terminal() {
            return Ok(None);
        }
        let mut buf = vec![];
        stdin.lock().read_to_end(&mut buf)?;
        // Empty stdin (e.g. /dev/null in a script) is not a value.
        Ok((!buf.is_empty()).then_some(buf))
    }
}

fn check_perms(p: &Option<String>) -> anyhow::Result<()> {
    if let Some(p) = p {
        u32::from_str_radix(p, 8).with_context(|| format!("invalid permissions {p:?}"))?;
    }
    Ok(())
}

fn b64(d: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(d)
}

pub async fn run(c: &Client, cmd: SecretCmd) -> anyhow::Result<i32> {
    match cmd {
        SecretCmd::Create(a) => {
            check_perms(&a.permissions)?;
            let name = a.name()?.to_string();
            let data = a
                .data()?
                .context("no value: use --from-literal, --from-file or pipe it on stdin")?;
            let req = CreateSecretRequest {
                name: name.clone(),
                data: b64(&data),
                permissions: a.permissions.clone().unwrap_or_else(|| "0600".into()),
                uid: a.uid.unwrap_or(0),
                gid: a.gid.unwrap_or(0),
            };
            let _: serde_json::Value = c.post("/secrets", Some(&req)).await?;
            println!("Secret {name} created");
        }
        SecretCmd::List { verbose, json } => {
            let list: Vec<Secret> = c.get("/secrets").await?;
            if json {
                print_json(&list)?;
            } else if verbose {
                let rows: Vec<Vec<String>> = list
                    .iter()
                    .map(|s| {
                        vec![
                            s.name.clone(),
                            s.size.to_string(),
                            s.permissions.clone(),
                            s.uid.to_string(),
                            s.gid.to_string(),
                        ]
                    })
                    .collect();
                table(&["NAME", "SIZE", "PERMISSIONS", "UID", "GID"], &rows);
            } else {
                let rows: Vec<Vec<String>> = list.iter().map(|s| vec![s.name.clone()]).collect();
                table(&["NAME"], &rows);
            }
        }
        SecretCmd::Update(a) => {
            check_perms(&a.permissions)?;
            let name = a.name()?.to_string();
            let Some(data) = a.data()? else {
                bail!(
                    "no value: use --from-literal, --from-file or pipe it on stdin \
                     (the API cannot change only permissions or ownership)"
                );
            };
            // The API resets uid/gid when omitted; keep the current values.
            let current = c
                .get::<Vec<Secret>>("/secrets")
                .await?
                .into_iter()
                .find(|s| s.name == name)
                .with_context(|| format!("secret {name} not found"))?;
            let req = UpdateSecretRequest {
                data: b64(&data),
                permissions: a.permissions.clone().unwrap_or_default(),
                uid: a.uid.unwrap_or(current.uid),
                gid: a.gid.unwrap_or(current.gid),
            };
            let _: serde_json::Value = c.patch(&format!("/secrets/{}", seg(&name)), &req).await?;
            println!("Secret {name} updated");
        }
        SecretCmd::Remove { name, name_flag } => {
            let name = name.or(name_flag).context("a secret name is required")?;
            let _: serde_json::Value = c.delete(&format!("/secrets/{}", seg(&name))).await?;
            println!("Secret {name} removed");
        }
    }
    Ok(0)
}
