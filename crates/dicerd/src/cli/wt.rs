//! `dicer worktree` (alias `wt`): push a git repository or worktree into a VM
//! with a self-contained `.git`, and bring the VM's commits and files back.
//!
//! Push stages a fresh clone of the current branch on the host (no hooks, no
//! remotes but a sanitised https `origin`, the user's identity), and uploads
//! its `.git` together with the working tree's tracked and untracked
//! (not ignored) files. Metadata in `.git/dicer/worktree.json` in the VM and
//! `wt.*` tags on the VM record what was pushed, so pull knows the base.
//!
//! Pull bundles the VM's commits, fetches them into `refs/dicer/<vm>/*` on the
//! host, fast-forwards the host branch and copies the VM's working tree back.

use super::{
    client::{Client, query, seg},
    cp,
    output::table,
    vm,
};
use anyhow::{Context, anyhow, bail};
use base64::Engine;
use clap::{ArgAction, Args, Subcommand};
use dicer_types::{
    exec::ExecResult,
    node::{CreateNodeRequest, CreateNodeResponse, Node, VmTagUpdate, VmTags},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    ffi::OsStr,
    io::Write,
    os::unix::fs::PermissionsExt,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

/// Where the metadata lives in the VM, relative to the worktree.
const META_DIR: &str = ".git/dicer";
const META_FILE: &str = ".git/dicer/worktree.json";
/// Ignore file for untracked files that should stay on the host.
const IGNORE_FILE: &str = ".dicerignore";
/// Guest directory that replaces the guest home as the root of pushed
/// worktrees (for tests with the `local` runtime).
const ROOT_ENV: &str = "DICER_WT_ROOT";
/// Host git settings copied into the pushed repository.
const SAFE_CONFIG: &[&str] = &[
    "user.name",
    "user.email",
    "core.autocrlf",
    "core.eol",
    "pull.rebase",
    "pull.ff",
    "push.default",
    "push.autoSetupRemote",
    "merge.conflictStyle",
    "diff.algorithm",
    "init.defaultBranch",
];

#[derive(Subcommand)]
pub enum WtCmd {
    /// Push a git worktree or repository into a VM.
    Push(PushArgs),
    /// Bring a VM's commits and files back into the host worktree.
    Pull(PullArgs),
    /// List VMs that hold a pushed worktree.
    #[command(visible_alias = "ls")]
    List(ListArgs),
}

#[derive(Args)]
pub struct PushArgs {
    /// VM hostname or name. With one argument it is taken as the VM when a
    /// VM has that name, otherwise as the path.
    pub vm: Option<String>,
    /// Repository or worktree to push (default `.`).
    pub path: Option<String>,
    /// Launch a new VM and push into it.
    #[arg(long)]
    pub launch: bool,
    /// Copy only this many commits of history.
    #[arg(long)]
    pub depth: Option<u32>,
    /// Replace a worktree already pushed to the same place in the VM.
    #[arg(long, short = 'f')]
    pub force: bool,
    /// Host group for --launch; needed when the daemon has several.
    #[arg(long)]
    pub hostgroup: Option<String>,
    /// Tag key=value for the launched VM, or to find the VM when none is
    /// named (repeatable).
    #[arg(long = "tag")]
    pub tags: Vec<String>,
    /// Keep the launched VM's state across shutdown (default true).
    #[arg(long, default_value_t = true, num_args = 0..=1, default_missing_value = "true", action = ArgAction::Set)]
    pub persistent: bool,
    /// Make the launched VM ephemeral.
    #[arg(long)]
    pub rm: bool,
}

#[derive(Args)]
pub struct PullArgs {
    /// VM hostname or name. With one argument it is taken as the VM when a
    /// VM has that name, otherwise as the path.
    pub vm: Option<String>,
    /// Host worktree to pull into (default `.`).
    pub path: Option<String>,
    /// Reset the host branch to the VM's when it cannot be fast-forwarded,
    /// and overwrite local changes.
    #[arg(long, short = 'f')]
    pub force: bool,
    /// Import commits only; do not copy the VM's working tree files.
    #[arg(long)]
    pub no_files: bool,
    /// Import commits into refs/dicer/<vm>/* without moving the host branch.
    #[arg(long)]
    pub no_merge: bool,
    /// Find the VM by these tags when none is named (repeatable).
    #[arg(long = "tag")]
    pub tags: Vec<String>,
    /// Show the commits pulled and commands to review them.
    #[arg(long, short = 'v')]
    pub verbose: bool,
}

#[derive(Args)]
pub struct ListArgs {
    /// Only VMs with this tag (repeatable).
    #[arg(long = "tag")]
    pub tags: Vec<String>,
}

/// What to push: the repository or worktree at `path`.
pub struct PushOpts {
    pub path: PathBuf,
    pub depth: Option<u32>,
    pub force: bool,
}

/// Where a push landed.
pub struct PushResult {
    /// Absolute path of the worktree in the VM.
    pub vm_path: String,
    pub branch: String,
    /// Host commit the VM's branch starts from.
    pub base_commit: String,
}

/// `.git/dicer/worktree.json` in the VM.
#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Meta {
    branch: String,
    /// Commit the host has and the VM's work starts from.
    base: String,
    host_path: String,
    client: String,
    /// Fingerprint of the host's uncommitted changes when last synced.
    fingerprint: String,
    /// Files of the worktree when last synced (relative paths).
    files: Vec<String>,
}

pub async fn run(c: &Client, cmd: WtCmd) -> anyhow::Result<i32> {
    match cmd {
        WtCmd::Push(a) => push(c, &a).await,
        WtCmd::Pull(a) => pull(c, &a).await,
        WtCmd::List(a) => list(c, &a).await,
    }
}

// ------------------------------------------------------------------ push

async fn push(c: &Client, a: &PushArgs) -> anyhow::Result<i32> {
    if a.launch && a.path.is_some() {
        bail!("with --launch give only the path");
    }
    let (vm, path) = if a.launch {
        (None, a.vm.clone())
    } else {
        split_args(c, a.vm.as_deref(), a.path.as_deref()).await?
    };
    let path = PathBuf::from(path.unwrap_or_else(|| ".".into()));
    let opts = PushOpts {
        path: path.clone(),
        depth: a.depth,
        force: a.force,
    };
    // Check the repository before launching anything.
    open_repo(&path)?;

    let (host, launched) = match vm {
        Some(v) => (c.resolve(&v).await?, false),
        None if a.launch => (launch(c, a).await?, true),
        None if !a.tags.is_empty() => (find_one(c, &a.tags, None).await?, false),
        None => bail!("name a VM, or pass --launch to create one"),
    };
    let res = match push_into(c, &host, &opts).await {
        Ok(r) => r,
        Err(e) if launched => {
            let _ = delete_vm(c, &host).await;
            return Err(e.context(format!("push failed; deleted the launched VM {host}")));
        }
        Err(e) => return Err(e),
    };
    println!(
        "Pushed {} ({}) to {host}:{}",
        res.branch,
        short(&res.base_commit),
        res.vm_path
    );
    println!("Shell: dicer vm shell {host} --cwd {}", res.vm_path);
    println!("Pull:  dicer wt pull {host} {}", path.display());
    Ok(0)
}

async fn launch(c: &Client, a: &PushArgs) -> anyhow::Result<String> {
    let group = match &a.hostgroup {
        Some(g) => g.clone(),
        None => vm::default_group(c)
            .await
            .context("pass --hostgroup to choose one")?,
    };
    let req = CreateNodeRequest {
        persistent: a.persistent && !a.rm,
        tags: a.tags.clone(),
        ..Default::default()
    };
    let res: CreateNodeResponse = c
        .post(
            &format!(
                "/hostgroup/{}/nodes{}",
                seg(&group),
                query([("wait", "agent")])
            ),
            Some(&req),
        )
        .await
        .context("launch a VM")?;
    println!("Launched VM {}", res.hostname);
    Ok(res.hostname)
}

async fn delete_vm(c: &Client, host: &str) -> anyhow::Result<()> {
    let n = c.resolve_node(host).await?;
    let _: serde_json::Value = c
        .delete(&format!(
            "/hostgroup/{}/nodes/{}?force=true",
            seg(&n.host_group),
            seg(host)
        ))
        .await?;
    Ok(())
}

/// Push the git repository or worktree at `opts.path` into the running VM
/// `host` (hostname or name), as the guest's default user. The current branch
/// lands at the same path relative to the guest's home as it has under the
/// host's home (or under the guest's home by its directory name).
pub async fn push_into(client: &Client, host: &str, opts: &PushOpts) -> anyhow::Result<PushResult> {
    let c = client;
    let host = c.resolve(host).await?;
    let repo = open_repo(&opts.path)?;
    let vm_path = vm_path(c, &host, &repo.top).await?;

    ensure_git(c, &host).await?;
    let check = guest_sh(c, &host, r#"if [ -e "$1" ]; then exit 4; fi"#, &[&vm_path]).await?;
    match check.code {
        0 => {}
        4 if opts.force => {
            guest_sh_ok(c, &host, r#"rm -rf -- "$1""#, &[&vm_path]).await?;
        }
        4 => bail!("{host}:{vm_path} already exists; pass --force to replace it"),
        n => bail!("checking the VM failed ({n}): {}", check.err.trim()),
    }

    let stage = tempfile::tempdir()?;
    let staged = stage.path().join("repo");
    stage_repo(&repo, opts.depth, stage.path(), &staged)?;

    let files = worktree_files(&repo.top)?;
    let meta = Meta {
        branch: repo.branch.clone(),
        base: repo.head.clone(),
        host_path: repo.top.to_string_lossy().to_string(),
        client: client_id(),
        fingerprint: fingerprint(&repo.top)?,
        files: files.iter().map(|(rel, _, _)| rel.clone()).collect(),
    };
    let meta_path = staged.join(META_FILE);
    std::fs::create_dir_all(meta_path.parent().unwrap())?;
    std::fs::write(&meta_path, serde_json::to_vec_pretty(&meta)?)?;

    let gitdir = staged.join(".git");
    let mut entries: Vec<cp::TarEntry> = cp::walk(&gitdir, &[])?
        .into_iter()
        .map(|(rel, md)| {
            let src = gitdir.join(&rel);
            (format!(".git/{rel}"), src, md)
        })
        .collect();
    entries.extend(files);
    cp::upload_entries(c, &host, &vm_path, entries).await?;

    // The clone has no index: build it from HEAD, keeping the files.
    guest_ok(c, &host, "git", &["-C", &vm_path, "reset", "-q"]).await?;
    set_tags(c, &host, &repo, &meta, &vm_path).await?;
    Ok(PushResult {
        vm_path,
        branch: repo.branch,
        base_commit: repo.head,
    })
}

/// Clone the current branch into `dest` and clean the clone's config.
fn stage_repo(repo: &Repo, depth: Option<u32>, cwd: &Path, dest: &Path) -> anyhow::Result<()> {
    let mut args: Vec<String> = vec![
        "clone".into(),
        "--quiet".into(),
        "--no-checkout".into(),
        "--no-local".into(),
        "--template=".into(),
        "--single-branch".into(),
        "--branch".into(),
        repo.branch.clone(),
    ];
    if let Some(d) = depth {
        args.push(format!("--depth={d}"));
    }
    args.push("--".into());
    args.push(repo.top.to_string_lossy().to_string());
    args.push(dest.to_string_lossy().to_string());
    git(cwd, &args).context("stage the repository")?;

    for r in git(dest, &["remote"])?.lines() {
        git(dest, &["remote", "remove", r])?;
    }
    let _ = git(
        dest,
        &[
            "config",
            "--remove-section",
            &format!("branch.{}", repo.branch),
        ],
    );
    for key in SAFE_CONFIG {
        if let Ok(v) = git(&repo.top, &["config", "--get", key]) {
            git(dest, &["config", key, &v])?;
        }
    }
    // The VM has no signing keys.
    git(dest, &["config", "commit.gpgsign", "false"])?;
    git(dest, &["config", "tag.gpgsign", "false"])?;
    if let Some(url) = upstream_url(repo) {
        git(dest, &["remote", "add", "origin", &url])?;
    }
    let hooks = dest.join(".git/hooks");
    let _ = std::fs::remove_dir_all(&hooks);
    std::fs::create_dir_all(&hooks)?;
    Ok(())
}

/// The https URL of the branch's upstream remote (or `origin`), without
/// credentials. SSH and git:// URLs are rewritten; local remotes give None.
fn upstream_url(repo: &Repo) -> Option<String> {
    let remote = git(
        &repo.top,
        &["config", "--get", &format!("branch.{}.remote", repo.branch)],
    )
    .ok()
    .filter(|r| r != ".")
    .unwrap_or_else(|| "origin".into());
    let url = git(
        &repo.top,
        &["config", "--get", &format!("remote.{remote}.url")],
    )
    .ok()?;
    https_url(&url)
}

fn https_url(url: &str) -> Option<String> {
    let url = url.trim();
    let (scheme, rest) = match url.split_once("://") {
        Some((s, r)) => (s, r),
        None => {
            // scp-like: [user@]host:path
            let (hostpart, path) = url.split_once(':')?;
            if hostpart.contains('/') || hostpart.is_empty() {
                return None;
            }
            let host = hostpart.rsplit('@').next()?;
            return Some(format!("https://{host}/{}", path.trim_start_matches('/')));
        }
    };
    let (authority, path) = rest.split_once('/').unwrap_or((rest, ""));
    let host_port = authority.rsplit('@').next()?;
    if host_port.is_empty() {
        return None;
    }
    match scheme {
        "https" | "http" => Some(format!("{scheme}://{host_port}/{path}")),
        "ssh" | "git" | "git+ssh" | "ssh+git" => {
            let host = match host_port.rsplit_once(':') {
                Some((h, p)) if p.chars().all(|c| c.is_ascii_digit()) => h,
                _ => host_port,
            };
            Some(format!("https://{host}/{path}"))
        }
        _ => None,
    }
}

/// Tracked and untracked (not ignored) files of the worktree that exist.
fn worktree_files(top: &Path) -> anyhow::Result<Vec<cp::TarEntry>> {
    let mut out = vec![];
    for rel in ls_files(top)? {
        let Some(s) = rel.to_str() else {
            tracing::warn!("skipping {}: not UTF-8", rel.to_string_lossy());
            continue;
        };
        let abs = top.join(&rel);
        let Ok(md) = std::fs::symlink_metadata(&abs) else {
            continue;
        };
        if md.is_file() || md.is_symlink() {
            out.push((s.to_string(), abs, md));
        }
    }
    Ok(out)
}

/// `git ls-files` of tracked and untracked, not ignored paths, honouring
/// `.dicerignore` for untracked ones.
fn ls_files(top: &Path) -> anyhow::Result<BTreeSet<PathBuf>> {
    let mut args = vec![
        "ls-files".to_string(),
        "-z".into(),
        "--cached".into(),
        "--others".into(),
        "--exclude-standard".into(),
    ];
    if top.join(IGNORE_FILE).is_file() {
        args.push(format!("--exclude-from={IGNORE_FILE}"));
    }
    let out = git_bytes(top, &args, None)?;
    Ok(split_nul(&out).map(bytes_path).collect())
}

fn split_nul(b: &[u8]) -> impl Iterator<Item = &[u8]> {
    b.split(|&c| c == 0).filter(|s| !s.is_empty())
}

fn bytes_path(b: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStrExt;
    PathBuf::from(OsStr::from_bytes(b))
}

/// A hash of the worktree's uncommitted changes (`clean` when there are none).
fn fingerprint(top: &Path) -> anyhow::Result<String> {
    let status = git_bytes(
        top,
        &["status", "--porcelain=v1", "-z", "--untracked-files=all"],
        None,
    )?;
    if status.is_empty() {
        return Ok("clean".into());
    }
    let mut paths: Vec<&[u8]> = vec![];
    let mut it = split_nul(&status);
    while let Some(e) = it.next() {
        if e.len() > 3 {
            paths.push(&e[3..]);
        }
        if e.first().is_some_and(|c| *c == b'R' || *c == b'C') {
            it.next();
        }
    }
    let mut list = vec![];
    for p in paths {
        if top.join(bytes_path(p)).is_file() && !p.contains(&b'\n') {
            list.extend_from_slice(p);
            list.push(b'\n');
        }
    }
    let hashes = if list.is_empty() {
        vec![]
    } else {
        git_bytes(top, &["hash-object", "--stdin-paths"], Some(&list))?
    };
    let mut all = status.clone();
    all.extend_from_slice(&hashes);
    Ok(
        String::from_utf8(git_bytes(top, &["hash-object", "--stdin"], Some(&all))?)?
            .trim()
            .to_string(),
    )
}

fn client_id() -> String {
    let user = nix::unistd::User::from_uid(nix::unistd::Uid::current())
        .ok()
        .flatten()
        .map(|u| u.name)
        .or_else(|| std::env::var("USER").ok())
        .unwrap_or_else(|| "unknown".into());
    let host = std::fs::read_to_string("/proc/sys/kernel/hostname")
        .map(|h| h.trim().to_string())
        .unwrap_or_else(|_| "localhost".into());
    format!("{user}@{host}")
}

async fn set_tags(
    c: &Client,
    host: &str,
    repo: &Repo,
    meta: &Meta,
    vm_path: &str,
) -> anyhow::Result<()> {
    let cur: VmTags = c.get(&format!("/vm/{}/tags", seg(host))).await?;
    let update = VmTagUpdate {
        remove: cur
            .tags
            .into_iter()
            .filter(|t| t.starts_with("wt."))
            .collect(),
        add: vec![
            format!("wt.repo={}", repo.name),
            format!("wt.branch={}", meta.branch),
            format!("wt.base={}", meta.base),
            format!("wt.path={vm_path}"),
            format!("wt.hostpath={}", meta.host_path),
            format!("wt.client={}", meta.client),
        ],
        ..Default::default()
    };
    let _: VmTags = c
        .patch(&format!("/vm/{}/tags", seg(host)), &update)
        .await
        .context("tag the VM")?;
    Ok(())
}

// ------------------------------------------------------------------ pull

async fn pull(c: &Client, a: &PullArgs) -> anyhow::Result<i32> {
    let (vm, path) = split_args(c, a.vm.as_deref(), a.path.as_deref()).await?;
    let path = PathBuf::from(path.unwrap_or_else(|| ".".into()));
    let repo = open_repo(&path)?;
    let host = match vm {
        Some(v) => c.resolve(&v).await?,
        None => find_one(c, &a.tags, Some(&repo)).await?,
    };
    let vm_path = vm_path(c, &host, &repo.top).await?;
    let meta_path = format!("{vm_path}/{META_FILE}");
    let r = guest_run(c, &host, "cat", &[&meta_path]).await?;
    if r.code != 0 {
        bail!(
            "no worktree of {} was pushed to {host} (looked for {vm_path}); run `dicer wt push` first",
            repo.top.display()
        );
    }
    let mut meta: Meta = serde_json::from_str(&r.out).context("read the worktree metadata")?;
    if meta.branch != repo.branch {
        bail!(
            "the host worktree is on branch {} but the VM was pushed from {}; check out {} first",
            repo.branch,
            meta.branch,
            meta.branch
        );
    }
    let now = fingerprint(&repo.top)?;
    if !a.no_merge && now != "clean" && now != meta.fingerprint && !a.force {
        bail!(
            "the host worktree has changed since it was pushed; commit or stash the changes, or pass --force to overwrite them"
        );
    }

    // The VM's HEAD and branch.
    let info = guest_sh_ok(
        c,
        &host,
        r#"cd "$1" && git rev-parse HEAD && (git symbolic-ref -q --short HEAD || true)"#,
        &[&vm_path],
    )
    .await?;
    let mut lines = info.lines();
    let target = lines
        .next()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| anyhow!("cannot read the VM's HEAD"))?
        .to_string();
    let vbranch = lines.next().unwrap_or("").trim().to_string();
    let (src_ref, short_ref) = if vbranch.is_empty() {
        ("HEAD".to_string(), "HEAD".to_string())
    } else {
        (format!("refs/heads/{vbranch}"), vbranch.clone())
    };
    let dicer_ref = format!("refs/dicer/{host}/{short_ref}");

    // Import the commits.
    if git_ok(
        &repo.top,
        &["cat-file", "-e", &format!("{target}^{{commit}}")],
    ) {
        git(&repo.top, &["update-ref", &dicer_ref, &target])?;
    } else {
        let bundle_vm = format!("{vm_path}/{META_DIR}/pull.bundle");
        guest_sh_ok(
            c,
            &host,
            r#"cd "$1" && mkdir -p .git/dicer && git bundle create --quiet "$2" "$3" "^$4""#,
            &[&vm_path, &bundle_vm, &src_ref, &meta.base],
        )
        .await
        .context("bundle the VM's commits")?;
        let tmp = tempfile::tempdir()?;
        let bundle = tmp.path().join("pull.bundle");
        let res = cp::read_file(c, &host, &bundle_vm, &bundle).await;
        let _ = guest_run(c, &host, "rm", &["-f", &bundle_vm]).await;
        res?;
        git(
            &repo.top,
            &[
                "fetch",
                "--quiet",
                "--no-tags",
                &bundle.to_string_lossy(),
                &format!("+{src_ref}:{dicer_ref}"),
            ],
        )
        .context("fetch the VM's commits")?;
    }

    let old = repo.head.clone();
    let count: u64 = git(
        &repo.top,
        &["rev-list", "--count", &format!("{old}..{target}")],
    )?
    .parse()
    .unwrap_or(0);
    if count > 0 {
        println!(
            "Fetched {count} commit{} from {host} into {dicer_ref}",
            if count == 1 { "" } else { "s" }
        );
    }
    if a.no_merge {
        println!("Merge with: git merge --ff-only {dicer_ref}");
        if a.verbose {
            review_hints(&old, &target, &host);
        }
        return Ok(0);
    }

    let fast_forward = target == old || is_ancestor(&repo.top, &old, &target);
    if !fast_forward {
        if !a.force {
            bail!(
                "{} cannot be fast-forwarded to the VM's {short_ref}: the host branch has commits the VM does not.\n\
                 The VM's work is in {dicer_ref}; merge it yourself (git merge {dicer_ref}),\n\
                 or pass --force to reset {} to it",
                repo.branch,
                repo.branch
            );
        }
        let saved = format!("refs/dicer/{host}/previous-head");
        git(&repo.top, &["update-ref", &saved, &old])?;
        println!("Saved the previous {} in {saved}", repo.branch);
    }
    if target != old {
        if a.no_files {
            if fast_forward {
                git(&repo.top, &["merge", "--ff-only", "--quiet", &target])?;
            } else {
                git(&repo.top, &["reset", "--hard", "--quiet", &target])?;
            }
        } else {
            // Move the branch and index; the files come from the VM below.
            git(&repo.top, &["reset", "--quiet", &target])?;
        }
        println!(
            "{} {} {}..{}",
            if fast_forward {
                "Fast-forwarded"
            } else {
                "Reset"
            },
            repo.branch,
            short(&old),
            short(&target)
        );
    } else if count == 0 {
        println!("No new commits in {host}");
    }

    if a.no_files {
        meta.base = target.clone();
    } else {
        let (updated, removed, files) = sync_files(c, &host, &vm_path, &repo, &meta).await?;
        println!("Files: {updated} updated, {removed} removed");
        meta.base = target.clone();
        meta.files = files;
        meta.fingerprint = fingerprint(&repo.top)?;
    }
    cp::write_file(c, &host, &meta_path, serde_json::to_vec_pretty(&meta)?).await?;
    set_tags(c, &host, &repo, &meta, &vm_path).await?;
    if a.verbose {
        if count > 0 {
            let log = git(
                &repo.top,
                &["log", "--oneline", &format!("{old}..{target}")],
            )?;
            println!("{log}");
        }
        review_hints(&old, &target, &host);
    }
    Ok(0)
}

fn review_hints(old: &str, new: &str, host: &str) {
    println!("Review:");
    println!("  git log --stat {}..{}", short(old), short(new));
    println!("  git diff {}", short(old));
    println!("  git for-each-ref refs/dicer/{host}");
}

/// Copy the VM's working tree over the host's. Returns the number of files
/// written and removed, and the VM's file list.
async fn sync_files(
    c: &Client,
    host: &str,
    vm_path: &str,
    repo: &Repo,
    meta: &Meta,
) -> anyhow::Result<(usize, usize, Vec<String>)> {
    let tar_vm = format!("{vm_path}/{META_DIR}/pull.tar");
    let list_vm = format!("{vm_path}/{META_DIR}/pull-files");
    guest_sh_ok(
        c,
        host,
        r#"set -e
cd "$1"
mkdir -p .git/dicer
if [ -f .dicerignore ]; then
  git ls-files -z --cached --others --exclude-standard --exclude-from=.dicerignore > "$3"
else
  git ls-files -z --cached --others --exclude-standard > "$3"
fi
tar --null --no-recursion --ignore-failed-read -T "$3" -cf "$2" 2>/dev/null"#,
        &[vm_path, &tar_vm, &list_vm],
    )
    .await
    .context("pack the VM's files (needs git and GNU tar in the VM)")?;
    let tmp = tempfile::tempdir()?;
    let tar_path = tmp.path().join("pull.tar");
    let res = cp::read_file(c, host, &tar_vm, &tar_path).await;
    let _ = guest_run(c, host, "rm", &["-f", &tar_vm, &list_vm]).await;
    res?;

    let top = repo.top.clone();
    let (updated, vm_files) =
        tokio::task::spawn_blocking(move || apply_tar(&tar_path, &top)).await??;

    // Paths that were part of the worktree but are gone in the VM.
    let mut candidates: BTreeSet<PathBuf> = meta.files.iter().map(PathBuf::from).collect();
    candidates.extend(
        split_nul(&git_bytes(
            &repo.top,
            &["ls-files", "-z", "--cached"],
            None,
        )?)
        .map(bytes_path),
    );
    let mut removed = 0;
    for rel in candidates.difference(&vm_files) {
        if !safe_rel(rel) {
            continue;
        }
        let abs = repo.top.join(rel);
        match std::fs::symlink_metadata(&abs) {
            Ok(md) if !md.is_dir() => {
                std::fs::remove_file(&abs).with_context(|| format!("remove {}", abs.display()))?;
                removed += 1;
                // Drop directories this left empty.
                let mut dir = abs.parent();
                while let Some(d) = dir {
                    if d == repo.top || std::fs::remove_dir(d).is_err() {
                        break;
                    }
                    dir = d.parent();
                }
            }
            _ => {}
        }
    }
    let files = vm_files
        .iter()
        .filter_map(|p| p.to_str().map(str::to_string))
        .collect();
    Ok((updated, removed, files))
}

fn safe_rel(p: &Path) -> bool {
    !p.as_os_str().is_empty() && p.components().all(|c| matches!(c, Component::Normal(_)))
}

/// Write the tar's files under `top`, skipping files that are already the
/// same. Returns the number written and the set of paths in the tar.
fn apply_tar(tar_path: &Path, top: &Path) -> anyhow::Result<(usize, BTreeSet<PathBuf>)> {
    let mut ar = tar::Archive::new(std::fs::File::open(tar_path)?);
    let mut seen = BTreeSet::new();
    let mut updated = 0;
    for entry in ar.entries()? {
        let mut entry = entry?;
        let rel = entry.path()?.into_owned();
        if !safe_rel(&rel) || rel.starts_with(".git") {
            continue;
        }
        let dest = top.join(&rel);
        let kind = entry.header().entry_type();
        let existing = std::fs::symlink_metadata(&dest).ok();
        if kind.is_dir() {
            std::fs::create_dir_all(&dest)?;
            continue;
        }
        seen.insert(rel.clone());
        if existing.as_ref().is_some_and(|m| m.is_dir()) {
            bail!(
                "cannot replace the directory {} with a file",
                dest.display()
            );
        }
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        if kind.is_symlink() {
            let target = entry
                .link_name()?
                .ok_or_else(|| anyhow!("symlink {} has no target", rel.display()))?
                .into_owned();
            if existing.as_ref().is_some_and(|m| m.is_symlink())
                && std::fs::read_link(&dest).ok().as_deref() == Some(target.as_path())
            {
                continue;
            }
            if existing.is_some() {
                std::fs::remove_file(&dest)?;
            }
            std::os::unix::fs::symlink(&target, &dest)?;
            updated += 1;
        } else if kind.is_file() {
            let mode = entry.header().mode()? & 0o777;
            let mut data = Vec::with_capacity(entry.size() as usize);
            std::io::Read::read_to_end(&mut entry, &mut data)?;
            if let Some(m) = &existing
                && m.is_file()
                && m.permissions().mode() & 0o111 == mode & 0o111
                && std::fs::read(&dest).is_ok_and(|cur| cur == data)
            {
                continue;
            }
            if existing.is_some_and(|m| m.is_symlink()) {
                std::fs::remove_file(&dest)?;
            }
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create(true)
                .truncate(true)
                .open(&dest)
                .with_context(|| format!("write {}", dest.display()))?;
            f.write_all(&data)?;
            f.set_permissions(std::fs::Permissions::from_mode(mode))?;
            updated += 1;
        }
    }
    Ok((updated, seen))
}

// ------------------------------------------------------------------ list

async fn list(c: &Client, a: &ListArgs) -> anyhow::Result<i32> {
    let nodes: Vec<Node> = c
        .get(&format!("/nodes{}", query([("tag_prefix", "wt.path=")])))
        .await?;
    let here = std::env::current_dir()
        .ok()
        .and_then(|d| open_repo(&d).ok())
        .map(|r| r.top.to_string_lossy().to_string());
    let me = client_id();
    let rows: Vec<Vec<String>> = nodes
        .iter()
        .filter(|n| a.tags.iter().all(|t| n.tags.contains(t)))
        .map(|n| {
            let tag = |k: &str| {
                n.tags
                    .iter()
                    .find_map(|t| t.strip_prefix(&format!("wt.{k}=")))
                    .unwrap_or_default()
                    .to_string()
            };
            let current = here.as_deref() == Some(tag("hostpath").as_str()) && tag("client") == me;
            vec![
                if current { "*" } else { "" }.to_string(),
                vm::name_of(n),
                n.hostname.clone(),
                vm::status_str(n.status),
                tag("repo"),
                tag("branch"),
                short(&tag("base")).to_string(),
                tag("path"),
            ]
        })
        .collect();
    table(
        &[
            "", "NAME", "HOSTNAME", "STATUS", "REPO", "BRANCH", "BASE", "PATH",
        ],
        &rows,
    );
    Ok(0)
}

// ------------------------------------------------------------------ helpers

/// With one positional argument, decide whether it names a VM or a path.
async fn split_args(
    c: &Client,
    first: Option<&str>,
    second: Option<&str>,
) -> anyhow::Result<(Option<String>, Option<String>)> {
    match (first, second) {
        (Some(v), Some(p)) => Ok((Some(v.into()), Some(p.into()))),
        (Some(one), None) => match c.resolve(one).await {
            Ok(_) => Ok((Some(one.into()), None)),
            Err(_) if Path::new(one).exists() => Ok((None, Some(one.into()))),
            Err(e) => Err(e),
        },
        _ => Ok((None, None)),
    }
}

/// The one VM with all `tags`, and (when `repo` is given and no tags are)
/// holding a worktree pushed from `repo` by this client.
async fn find_one(c: &Client, tags: &[String], repo: Option<&Repo>) -> anyhow::Result<String> {
    let nodes = c.nodes(None).await?;
    let mut want: Vec<String> = tags.to_vec();
    if let (Some(r), true) = (repo, tags.is_empty()) {
        want.push(format!("wt.hostpath={}", r.top.to_string_lossy()));
        want.push(format!("wt.client={}", client_id()));
    }
    if want.is_empty() {
        bail!("name a VM");
    }
    let found: Vec<&Node> = nodes
        .iter()
        .filter(|n| want.iter().all(|t| n.tags.contains(t)))
        .collect();
    match found.as_slice() {
        [n] => Ok(n.hostname.clone()),
        [] => bail!("no VM matches {}; name the VM", want.join(", ")),
        _ => bail!(
            "several VMs match ({}); name the VM",
            found
                .iter()
                .map(|n| n.hostname.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        ),
    }
}

fn short(sha: &str) -> &str {
    &sha[..sha.len().min(7)]
}

/// The worktree's path in the VM: the host path relative to the host's home,
/// under the guest's home (or `$DICER_WT_ROOT`); outside the home, the
/// directory name.
async fn vm_path(c: &Client, host: &str, top: &Path) -> anyhow::Result<String> {
    let root = match std::env::var(ROOT_ENV) {
        Ok(r) if !r.trim().is_empty() => r,
        _ => {
            let r = guest_run(c, host, "printenv", &["HOME"]).await?;
            let h = r.out.trim().to_string();
            if r.code != 0 || !h.starts_with('/') {
                bail!("cannot find the default user's home in {host}");
            }
            h
        }
    };
    Ok(format!(
        "{}/{}",
        root.trim_end_matches('/'),
        relative_to_home(top).to_string_lossy()
    ))
}

fn relative_to_home(top: &Path) -> PathBuf {
    if let Some(home) = std::env::var_os("HOME")
        && let Ok(home) = std::fs::canonicalize(home)
        && let Ok(rel) = top.strip_prefix(&home)
        && !rel.as_os_str().is_empty()
    {
        return rel.to_path_buf();
    }
    PathBuf::from(top.file_name().unwrap_or_else(|| OsStr::new("repo")))
}

// ------------------------------------------------------------------ host git

struct Repo {
    /// Canonical top-level directory of the worktree.
    top: PathBuf,
    branch: String,
    head: String,
    /// Repository name (of the main worktree for linked worktrees).
    name: String,
}

fn open_repo(path: &Path) -> anyhow::Result<Repo> {
    let abs = std::path::absolute(path).with_context(|| format!("resolve {}", path.display()))?;
    if !abs.is_dir() {
        bail!("{} is not a directory", path.display());
    }
    let top = git(&abs, &["rev-parse", "--show-toplevel"])
        .map_err(|_| anyhow!("{} is not in a git worktree", path.display()))?;
    let top = std::fs::canonicalize(&top).with_context(|| format!("resolve {top}"))?;
    let branch = git(&top, &["symbolic-ref", "-q", "--short", "HEAD"])
        .map_err(|_| anyhow!("HEAD is detached in {}; check out a branch", top.display()))?;
    let head = git(&top, &["rev-parse", "-q", "--verify", "HEAD^{commit}"])
        .map_err(|_| anyhow!("{} has no commits yet", top.display()))?;
    let common = git(
        &top,
        &["rev-parse", "--path-format=absolute", "--git-common-dir"],
    )
    .map(PathBuf::from)
    .ok();
    let name = common
        .as_deref()
        .and_then(|c| {
            if c.file_name() == Some(OsStr::new(".git")) {
                c.parent().and_then(Path::file_name)
            } else {
                c.file_name()
            }
        })
        .or(top.file_name())
        .map(|n| n.to_string_lossy().trim_end_matches(".git").to_string())
        .unwrap_or_default();
    Ok(Repo {
        top,
        branch,
        head,
        name,
    })
}

fn git_command(dir: &Path) -> Command {
    let mut cmd = Command::new("git");
    cmd.arg("-C")
        .arg(dir)
        .env_remove("GIT_DIR")
        .env_remove("GIT_WORK_TREE")
        .env_remove("GIT_INDEX_FILE")
        .env_remove("GIT_COMMON_DIR")
        .env("GIT_TERMINAL_PROMPT", "0");
    cmd
}

/// Run git in `dir` and return its stdout; fails with git's stderr.
fn git_bytes<S: AsRef<OsStr>>(
    dir: &Path,
    args: &[S],
    input: Option<&[u8]>,
) -> anyhow::Result<Vec<u8>> {
    let mut cmd = git_command(dir);
    cmd.args(args)
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = cmd.spawn().context("run git (is it installed?)")?;
    if let Some(data) = input {
        let mut stdin = child.stdin.take().unwrap();
        let data = data.to_vec();
        std::thread::spawn(move || stdin.write_all(&data));
    }
    let out = child.wait_with_output()?;
    if !out.status.success() {
        let words: Vec<String> = args
            .iter()
            .map(|a| a.as_ref().to_string_lossy().to_string())
            .collect();
        bail!(
            "git {} failed: {}",
            words.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(out.stdout)
}

fn git<S: AsRef<OsStr>>(dir: &Path, args: &[S]) -> anyhow::Result<String> {
    Ok(String::from_utf8_lossy(&git_bytes(dir, args, None)?)
        .trim()
        .to_string())
}

fn git_ok(dir: &Path, args: &[&str]) -> bool {
    git_command(dir)
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

fn is_ancestor(dir: &Path, a: &str, b: &str) -> bool {
    git_ok(dir, &["merge-base", "--is-ancestor", a, b])
}

// ------------------------------------------------------------------ guest exec

struct Run {
    code: i32,
    out: String,
    err: String,
}

/// Make sure git is installed in the VM, installing it as root with the
/// guest's package manager when it is missing.
async fn ensure_git(c: &Client, host: &str) -> anyhow::Result<()> {
    const HAS_GIT: &str = "command -v git >/dev/null 2>&1";
    if guest_sh(c, host, HAS_GIT, &[]).await?.code == 0 {
        return Ok(());
    }
    tracing::info!("Installing git in {host}");
    let script = r#"set -e
if command -v apt-get >/dev/null 2>&1; then
  export DEBIAN_FRONTEND=noninteractive
  apt-get update -qq >/dev/null
  apt-get install -y -qq --no-install-recommends git >/dev/null
elif command -v apk >/dev/null 2>&1; then
  apk add --no-cache git >/dev/null
elif command -v dnf >/dev/null 2>&1; then
  dnf install -y -q git >/dev/null
else
  echo "no supported package manager" >&2
  exit 1
fi"#;
    let r = guest_run_as(c, host, Some("0"), "/bin/sh", &["-c", script]).await?;
    if r.code != 0 || guest_sh(c, host, HAS_GIT, &[]).await?.code != 0 {
        bail!(
            "git is not installed in VM {host} and installing it failed: {}",
            r.err.trim()
        );
    }
    Ok(())
}

/// Run a program directly in the VM as the default user and collect output.
async fn guest_run(c: &Client, host: &str, cmd: &str, args: &[&str]) -> anyhow::Result<Run> {
    guest_run_as(c, host, None, cmd, args).await
}

/// Run a program directly in the VM as `uid` (default: the default user).
async fn guest_run_as(
    c: &Client,
    host: &str,
    uid: Option<&str>,
    cmd: &str,
    args: &[&str],
) -> anyhow::Result<Run> {
    let mut q: Vec<(&str, &str)> = vec![("cmd", cmd), ("stdio", "base64"), ("buffered", "true")];
    q.extend(args.iter().map(|a| ("args", *a)));
    if let Some(u) = uid {
        q.push(("uid", u));
    }
    let res: ExecResult = c
        .post::<(), _>(&format!("/vm/{}/exec{}", seg(host), query(q)), None)
        .await
        .with_context(|| format!("run {cmd} in {host}"))?;
    let decode = |s: &str| -> String {
        if res.encoding == "base64" {
            base64::engine::general_purpose::STANDARD
                .decode(s.trim())
                .map(|b| String::from_utf8_lossy(&b).to_string())
                .unwrap_or_default()
        } else {
            s.to_string()
        }
    };
    let out = decode(&res.stdout);
    let mut err = decode(&res.stderr);
    if !res.error.is_empty() {
        err = format!("{}{err}", res.error);
    }
    let code = if !res.error.is_empty() && res.exit_code == 0 {
        1
    } else {
        res.exit_code
    };
    Ok(Run { code, out, err })
}

async fn guest_ok(c: &Client, host: &str, cmd: &str, args: &[&str]) -> anyhow::Result<String> {
    let r = guest_run(c, host, cmd, args).await?;
    if r.code != 0 {
        bail!("{cmd} failed in {host} ({}): {}", r.code, r.err.trim());
    }
    Ok(r.out)
}

/// Run a `/bin/sh` script in the VM; `args` are its `$1`, `$2`, ...
async fn guest_sh(c: &Client, host: &str, script: &str, args: &[&str]) -> anyhow::Result<Run> {
    let mut all = vec!["-c", script, "sh"];
    all.extend_from_slice(args);
    guest_run(c, host, "/bin/sh", &all).await
}

async fn guest_sh_ok(
    c: &Client,
    host: &str,
    script: &str,
    args: &[&str],
) -> anyhow::Result<String> {
    let r = guest_sh(c, host, script, args).await?;
    if r.code != 0 {
        bail!("command failed in {host} ({}): {}", r.code, r.err.trim());
    }
    Ok(r.out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn https_urls() {
        assert_eq!(
            https_url("git@github.com:owner/repo.git").as_deref(),
            Some("https://github.com/owner/repo.git")
        );
        assert_eq!(
            https_url("ssh://git@gitlab.example.com:2222/g/r.git").as_deref(),
            Some("https://gitlab.example.com/g/r.git")
        );
        assert_eq!(
            https_url("https://user:token@github.com/o/r").as_deref(),
            Some("https://github.com/o/r")
        );
        assert_eq!(
            https_url("git://example.org/r.git").as_deref(),
            Some("https://example.org/r.git")
        );
        assert_eq!(https_url("/srv/git/r.git"), None);
        assert_eq!(https_url("file:///srv/git/r.git"), None);
        assert_eq!(https_url("../other"), None);
    }

    #[test]
    fn safe_paths() {
        assert!(safe_rel(Path::new("a/b")));
        assert!(!safe_rel(Path::new("../a")));
        assert!(!safe_rel(Path::new("/etc/passwd")));
        assert!(!safe_rel(Path::new("")));
    }
}
