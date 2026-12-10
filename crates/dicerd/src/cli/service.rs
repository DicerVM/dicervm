//! `dicer service generate`: a systemd unit that runs `dicer up`.

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use std::path::{Path, PathBuf};

#[derive(Subcommand)]
pub enum ServiceCmd {
    /// Print (or install) a systemd unit that runs `dicer up CONFIG`.
    Generate(GenerateArgs),
}

#[derive(Args)]
pub struct GenerateArgs {
    /// Daemon config file.
    #[arg(default_value = "dicer.yaml")]
    pub config: PathBuf,
    /// Write /etc/systemd/system/NAME.service, reload systemd, then enable
    /// and start the service.
    #[arg(long)]
    pub install: bool,
    /// Unit name.
    #[arg(long, default_value = "dicer")]
    pub name: String,
    /// Run the service as this user (through sudo; the user needs
    /// passwordless sudo for dicer). Default: root.
    #[arg(long)]
    pub user: Option<String>,
    /// Working directory of the service (default: the current directory).
    #[arg(long)]
    pub working_directory: Option<PathBuf>,
    /// Seconds systemd waits for the daemon to stop its VMs. Keep it above
    /// the config's `shutdown_timeout` (default 60s).
    #[arg(long, default_value_t = 120)]
    pub timeout_stop_sec: u32,
    /// Suspend running persistent VMs to disk when the service stops and
    /// restore them when it starts (passes `--suspend-on-shutdown` to
    /// `dicer up`).
    #[arg(long)]
    pub suspend_on_shutdown: bool,
    /// With --install: replace an existing unit.
    #[arg(long)]
    pub force: bool,
    /// Extra arguments for `dicer up` (after `--`), e.g. `-- --force`.
    #[arg(last = true)]
    pub up_args: Vec<String>,
}

/// Where systemd looks for units, for detecting dicer-thinpool.service.
const UNIT_DIRS: [&str; 4] = [
    "/etc/systemd/system",
    "/run/systemd/system",
    "/usr/lib/systemd/system",
    "/lib/systemd/system",
];
const THINPOOL_UNIT: &str = "dicer-thinpool.service";

/// The inputs of a unit file.
pub struct Unit<'a> {
    pub name: &'a str,
    pub binary: &'a Path,
    pub config: &'a Path,
    pub user: Option<&'a str>,
    pub working_directory: &'a Path,
    pub timeout_stop_sec: u32,
    pub thinpool: bool,
    pub up_args: &'a [String],
}

/// Quote an ExecStart word for systemd when it needs it.
fn quote(s: &str) -> String {
    if !s.is_empty()
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._-+=:,@".contains(c))
    {
        return s.to_string();
    }
    let mut q = String::from("\"");
    for c in s.chars() {
        match c {
            '"' | '\\' => {
                q.push('\\');
                q.push(c);
            }
            // `%` starts a specifier and `$` a variable.
            '%' => q.push_str("%%"),
            '$' => q.push_str("$$"),
            _ => q.push(c),
        }
    }
    q.push('"');
    q
}

fn path_word(p: &Path) -> String {
    quote(&p.to_string_lossy())
}

pub fn render(u: &Unit) -> String {
    let mut after = vec!["network-online.target", "containerd.service"];
    let mut requires = vec![];
    if u.thinpool {
        after.push(THINPOOL_UNIT);
        requires.push(THINPOOL_UNIT);
    }
    let mut exec = vec![];
    let user = u.user.filter(|u| *u != "root");
    if user.is_some() {
        exec.push("/usr/bin/sudo".to_string());
        exec.push("-E".to_string());
    }
    exec.push(path_word(u.binary));
    exec.push("up".into());
    exec.push(path_word(u.config));
    exec.extend(u.up_args.iter().map(|a| quote(a)));

    let mut s = String::new();
    s.push_str("[Unit]\n");
    s.push_str(&format!("Description=DicerVM daemon ({})\n", u.name));
    s.push_str("Documentation=https://github.com/DicerVM/dicervm\n");
    s.push_str(&format!("After={}\n", after.join(" ")));
    s.push_str("Wants=network-online.target containerd.service\n");
    if !requires.is_empty() {
        s.push_str(&format!("Requires={}\n", requires.join(" ")));
    }
    s.push_str("\n[Service]\n");
    s.push_str("Type=simple\n");
    s.push_str(&format!("User={}\n", user.unwrap_or("root")));
    s.push_str(&format!(
        "WorkingDirectory={}\n",
        path_word(u.working_directory)
    ));
    s.push_str(&format!("ExecStart={}\n", exec.join(" ")));
    s.push_str("Restart=on-failure\n");
    s.push_str("RestartSec=5\n");
    // Stop the daemon first and let it shut its VMs down; anything left in
    // the cgroup (Firecracker) is killed when the timeout runs out.
    s.push_str("KillMode=mixed\n");
    s.push_str(&format!("TimeoutStopSec={}\n", u.timeout_stop_sec));
    s.push_str("LimitNOFILE=1048576\n");
    s.push_str("\n[Install]\n");
    s.push_str("WantedBy=multi-user.target\n");
    s
}

/// Arguments for `dicer up` after the config file.
fn up_args(suspend_on_shutdown: bool, extra: &[String]) -> Vec<String> {
    let flag = "--suspend-on-shutdown";
    let mut args = vec![];
    if suspend_on_shutdown && !extra.iter().any(|x| x == flag) {
        args.push(flag.to_string());
    }
    args.extend(extra.iter().cloned());
    args
}

fn check_name(name: &str) -> anyhow::Result<()> {
    if name.is_empty()
        || name.ends_with(".service")
        || !name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "-_.@".contains(c))
    {
        bail!("invalid service name {name:?} (give it without .service)");
    }
    Ok(())
}

fn absolute(p: &Path) -> anyhow::Result<PathBuf> {
    let p = if p.is_absolute() {
        p.to_path_buf()
    } else {
        std::env::current_dir()?.join(p)
    };
    Ok(p.canonicalize().unwrap_or(p))
}

fn systemctl(args: &[&str]) -> anyhow::Result<()> {
    let status = std::process::Command::new("systemctl")
        .args(args)
        .status()
        .context("run systemctl")?;
    if !status.success() {
        bail!("systemctl {} failed ({status})", args.join(" "));
    }
    Ok(())
}

pub fn run(cmd: &ServiceCmd) -> anyhow::Result<i32> {
    let ServiceCmd::Generate(a) = cmd;
    check_name(&a.name)?;
    let config = absolute(&a.config)?;
    if !config.is_file() {
        bail!("config file {} does not exist", config.display());
    }
    let cfg = dicerd::config::Config::load(&config)
        .with_context(|| format!("{} is not a valid config", config.display()))?;
    // The daemon gives its VMs `shutdown_timeout` to stop or suspend, then
    // tears down networking; systemd kills it at TimeoutStopSec.
    let needed = cfg.shutdown_timeout().as_secs() + 10;
    if u64::from(a.timeout_stop_sec) < needed {
        tracing::warn!(
            "--timeout-stop-sec {} is short for shutdown_timeout {:?}; systemd may kill VMs before they stop or suspend (use at least {needed})",
            a.timeout_stop_sec,
            cfg.shutdown_timeout()
        );
    }
    let up_args = up_args(a.suspend_on_shutdown, &a.up_args);
    let working_directory = match &a.working_directory {
        Some(d) => absolute(d)?,
        None => std::env::current_dir()?,
    };
    if !working_directory.is_dir() {
        bail!(
            "working directory {} does not exist",
            working_directory.display()
        );
    }
    let binary = std::env::current_exe().context("find the dicer binary")?;
    let thinpool = UNIT_DIRS
        .iter()
        .any(|d| Path::new(d).join(THINPOOL_UNIT).exists());
    let unit = render(&Unit {
        name: &a.name,
        binary: &binary,
        config: &config,
        user: a.user.as_deref(),
        working_directory: &working_directory,
        timeout_stop_sec: a.timeout_stop_sec,
        thinpool,
        up_args: &up_args,
    });
    if !a.install {
        print!("{unit}");
        return Ok(0);
    }
    if !nix::unistd::geteuid().is_root() {
        bail!("--install writes to /etc/systemd/system and needs root (try sudo)");
    }
    let path = PathBuf::from(format!("/etc/systemd/system/{}.service", a.name));
    if path.exists() && !a.force {
        bail!(
            "{} already exists; pass --force to replace it",
            path.display()
        );
    }
    dicerd::store::write_atomic(&path, unit.as_bytes(), 0o644)
        .with_context(|| format!("write {}", path.display()))?;
    tracing::info!("Wrote {}", path.display());
    systemctl(&["daemon-reload"])?;
    let svc = format!("{}.service", a.name);
    // `enable --now` does not restart a running service whose unit was replaced.
    systemctl(&["enable", &svc])?;
    systemctl(&["restart", &svc])?;
    tracing::info!(
        "Started {svc}. Logs: journalctl -u {} -f --output=cat",
        a.name
    );
    Ok(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn unit(thinpool: bool, user: Option<&str>, up_args: &[String]) -> String {
        render(&Unit {
            name: "dicer",
            binary: Path::new("/usr/local/bin/dicer"),
            config: Path::new("/root/k3s/dicer.yaml"),
            user,
            working_directory: Path::new("/root/k3s"),
            timeout_stop_sec: 240,
            thinpool,
            up_args,
        })
    }

    #[test]
    fn root_unit() {
        let u = unit(false, None, &[]);
        assert!(u.contains("After=network-online.target containerd.service\n"));
        assert!(!u.contains("Requires="));
        assert!(u.contains("User=root\n"));
        assert!(u.contains("WorkingDirectory=/root/k3s\n"));
        assert!(u.contains("ExecStart=/usr/local/bin/dicer up /root/k3s/dicer.yaml\n"));
        assert!(u.contains("TimeoutStopSec=240\n"));
        assert!(u.contains("KillMode=mixed\n"));
        assert!(u.contains("WantedBy=multi-user.target\n"));
        assert_eq!(unit(false, Some("root"), &[]), u);
    }

    #[test]
    fn thinpool_and_user() {
        let args = vec![
            "--force".to_string(),
            "--state-dir".into(),
            "/var/lib/my dicer".into(),
        ];
        let u = unit(true, Some("alex"), &args);
        assert!(
            u.contains("After=network-online.target containerd.service dicer-thinpool.service\n")
        );
        assert!(u.contains("Requires=dicer-thinpool.service\n"));
        assert!(u.contains("User=alex\n"));
        assert!(u.contains(
            "ExecStart=/usr/bin/sudo -E /usr/local/bin/dicer up /root/k3s/dicer.yaml --force --state-dir \"/var/lib/my dicer\"\n"
        ));
    }

    #[test]
    fn suspend_flag() {
        let force = vec!["--force".to_string()];
        assert_eq!(up_args(false, &force), force);
        assert_eq!(
            up_args(true, &force),
            vec!["--suspend-on-shutdown", "--force"]
        );
        let both = vec!["--suspend-on-shutdown".to_string()];
        assert_eq!(up_args(true, &both), both);
        let u = unit(false, None, &up_args(true, &[]));
        assert!(u.contains(
            "ExecStart=/usr/local/bin/dicer up /root/k3s/dicer.yaml --suspend-on-shutdown\n"
        ));
    }

    #[test]
    fn quoting() {
        assert_eq!(quote("plain/path.yaml"), "plain/path.yaml");
        assert_eq!(quote("a b"), "\"a b\"");
        assert_eq!(quote("50%$x\"\\"), "\"50%%$$x\\\"\\\\\"");
        assert_eq!(quote(""), "\"\"");
    }

    #[test]
    fn names() {
        check_name("dicer-k3s").unwrap();
        check_name("dicer@1").unwrap();
        assert!(check_name("dicer.service").is_err());
        assert!(check_name("a/b").is_err());
        assert!(check_name("").is_err());
    }
}
