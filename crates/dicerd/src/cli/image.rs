//! `dicer image`: images in DicerVM's containerd namespace. These commands
//! talk to containerd directly, not to the daemon.

use super::output::{ibytes, print_json, table};
use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use dicer_image::{ImageConfig, ImageInfo, ImageService};
use std::path::PathBuf;

/// How to reach containerd.
#[derive(Args, Clone)]
pub struct ContainerdArgs {
    /// containerd socket.
    #[arg(
        long,
        env = "DICER_CONTAINERD",
        default_value = dicer_image::DEFAULT_SOCKET,
        hide = true
    )]
    pub containerd: PathBuf,
    /// containerd namespace.
    #[arg(long, default_value = dicer_image::DEFAULT_NAMESPACE, hide = true)]
    pub namespace: String,
}

impl ContainerdArgs {
    pub async fn connect(&self, what: &str) -> anyhow::Result<ImageService> {
        if !nix::unistd::geteuid().is_root() {
            bail!("`dicer {what}` talks to containerd directly and needs root (try sudo)");
        }
        ImageService::connect(ImageConfig {
            socket: self.containerd.clone(),
            namespace: self.namespace.clone(),
            ..Default::default()
        })
        .await
    }
}

#[derive(Subcommand)]
pub enum ImageCmd {
    /// List the images pulled for VMs.
    #[command(visible_alias = "ls")]
    List(ListArgs),
    /// Remove an image. Refuses images VM disks or commits are built on.
    #[command(visible_aliases = ["rm", "delete"])]
    Remove(RemoveArgs),
    /// Remove every image no VM disk or commit is built on.
    Wipe(WipeArgs),
}

#[derive(Args)]
pub struct ListArgs {
    /// Print JSON.
    #[arg(long)]
    pub json: bool,
    #[command(flatten)]
    pub ctr: ContainerdArgs,
}

#[derive(Args)]
pub struct RemoveArgs {
    /// Image references.
    #[arg(required = true)]
    pub images: Vec<String>,
    /// Remove even when disks or commits are built on it (they keep working;
    /// the daemon pulls the image again when it needs it).
    #[arg(long, short = 'f')]
    pub force: bool,
    #[command(flatten)]
    pub ctr: ContainerdArgs,
}

#[derive(Args)]
pub struct WipeArgs {
    /// Only print what would be removed.
    #[arg(long)]
    pub dry_run: bool,
    #[command(flatten)]
    pub ctr: ContainerdArgs,
}

fn short_digest(d: &str) -> String {
    let hex = d.strip_prefix("sha256:").unwrap_or(d);
    hex.chars().take(12).collect()
}

fn created(secs: Option<i64>) -> String {
    secs.and_then(|s| chrono::DateTime::from_timestamp(s, 0))
        .map(|t| t.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "-".into())
}

/// Who uses an image, for humans: `vm-1, commit c1`.
fn users(i: &ImageInfo) -> String {
    if let Some(e) = &i.error {
        return format!("unknown ({e})");
    }
    if i.users.is_empty() {
        return "-".into();
    }
    i.users
        .iter()
        .map(|u| match u.strip_prefix("dicer/commit/") {
            Some(c) => format!("commit {c}"),
            None => u.strip_prefix("dicer/").unwrap_or(u).to_string(),
        })
        .collect::<Vec<_>>()
        .join(", ")
}

fn json(i: &ImageInfo) -> serde_json::Value {
    serde_json::json!({
        "reference": i.reference,
        "digest": i.digest,
        "created_at": i.created.and_then(|s| chrono::DateTime::from_timestamp(s, 0)),
        "size": i.size,
        "chain_id": i.chain_id,
        "unpacked": i.unpacked,
        "used_by": i.users,
        "error": i.error,
    })
}

pub async fn run(cmd: ImageCmd) -> anyhow::Result<i32> {
    match cmd {
        ImageCmd::List(a) => {
            let svc = a.ctr.connect("image list").await?;
            let images = svc.list_images().await?;
            if a.json {
                print_json(&images.iter().map(json).collect::<Vec<_>>())?;
                return Ok(0);
            }
            let rows: Vec<Vec<String>> = images
                .iter()
                .map(|i| {
                    vec![
                        i.reference.clone(),
                        short_digest(&i.digest),
                        i.size.map(ibytes).unwrap_or_else(|| "-".into()),
                        created(i.created),
                        if i.unpacked { "yes" } else { "no" }.into(),
                        users(i),
                    ]
                })
                .collect();
            table(
                &["IMAGE", "DIGEST", "SIZE", "CREATED", "UNPACKED", "USED BY"],
                &rows,
            );
            Ok(0)
        }
        ImageCmd::Remove(a) => {
            let svc = a.ctr.connect("image remove").await?;
            let mut code = 0;
            for img in &a.images {
                match svc.remove_image(img, a.force).await {
                    Ok(()) => println!("Removed {img}"),
                    Err(e) => {
                        eprintln!("Error: {e:#}");
                        code = 1;
                    }
                }
            }
            Ok(code)
        }
        ImageCmd::Wipe(a) => {
            let svc = a.ctr.connect("image wipe").await?;
            let images = svc.list_images().await?;
            let mut code = 0;
            let mut removed = 0;
            for i in &images {
                if !i.is_unused() {
                    println!("Kept {} (used by {})", i.reference, users(i));
                    continue;
                }
                if a.dry_run {
                    println!("Would remove {}", i.reference);
                    continue;
                }
                // remove_image checks again, in case a VM was created since.
                match svc
                    .remove_image(&i.reference, false)
                    .await
                    .with_context(|| format!("remove {}", i.reference))
                {
                    Ok(()) => {
                        println!("Removed {}", i.reference);
                        removed += 1;
                    }
                    Err(e) => {
                        eprintln!("Error: {e:#}");
                        code = 1;
                    }
                }
            }
            if !a.dry_run {
                println!("Removed {removed} of {} images", images.len());
            }
            Ok(code)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats() {
        assert_eq!(short_digest("sha256:0123456789abcdef"), "0123456789ab");
        let mut i = ImageInfo {
            reference: "r".into(),
            digest: "d".into(),
            created: Some(0),
            size: Some(1),
            chain_id: Some("c".into()),
            unpacked: true,
            users: vec!["dicer/vm-1".into(), "dicer/commit/c1".into()],
            error: None,
        };
        assert_eq!(users(&i), "vm-1, commit c1");
        assert_eq!(created(i.created), "1970-01-01 00:00:00");
        i.users.clear();
        assert_eq!(users(&i), "-");
        i.error = Some("x".into());
        assert_eq!(users(&i), "unknown (x)");
    }
}
