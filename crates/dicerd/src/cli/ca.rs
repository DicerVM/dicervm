//! `dicer ca`: manage host-group CAs on the daemon's host. Works on the
//! state directory directly and does not contact the daemon, so it needs the
//! same privileges as the daemon (root).

use anyhow::{Context, bail};
use clap::{Args, Subcommand};
use dicerd::ca::{Ca, LEAF_DAYS, ca_dir};
use std::{
    os::unix::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Subcommand)]
pub enum CaCmd {
    /// Create the CA for a host group (kept until it nears expiry).
    Init(InitArgs),
    /// Issue a certificate for a host or IP address from a host group's CA.
    Issue(IssueArgs),
}

#[derive(Args)]
pub struct StateDir {
    /// The daemon's state directory.
    #[arg(long, default_value = "/var/lib/dicer")]
    pub state_dir: PathBuf,
}

#[derive(Args)]
pub struct InitArgs {
    /// Host group the CA belongs to.
    #[arg(long, short = 'g')]
    pub hostgroup: String,
    /// Replace an existing CA. VMs keep trusting the old one until it is
    /// removed in each VM with `dicer-agent ca remove`.
    #[arg(long)]
    pub force: bool,
    #[command(flatten)]
    pub dir: StateDir,
}

#[derive(Args)]
pub struct IssueArgs {
    /// Host group whose CA signs the certificate.
    #[arg(long, short = 'g')]
    pub hostgroup: String,
    /// DNS name or IP address the certificate is for.
    #[arg(long)]
    pub host: String,
    /// Output path prefix: writes PREFIX.crt and PREFIX.key. An existing
    /// directory gets HOST.crt and HOST.key. Default: HOST in the current
    /// directory.
    #[arg(long, short = 'o')]
    pub out: Option<PathBuf>,
    /// Validity in days.
    #[arg(long, default_value_t = LEAF_DAYS)]
    pub days: i64,
    #[command(flatten)]
    pub dir: StateDir,
}

fn valid_group(g: &str) -> anyhow::Result<()> {
    if g.is_empty() || !g.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
        bail!("invalid host group name {g:?}");
    }
    Ok(())
}

pub fn run(cmd: &CaCmd) -> anyhow::Result<i32> {
    match cmd {
        CaCmd::Init(a) => init(a),
        CaCmd::Issue(a) => issue(a),
    }
}

fn init(a: &InitArgs) -> anyhow::Result<i32> {
    valid_group(&a.hostgroup)?;
    let dir = ca_dir(&a.dir.state_dir, &a.hostgroup);
    let (_, created) = Ca::load_or_create(&dir, &a.hostgroup, a.force)?;
    if created {
        println!("Created CA for {} in {}", a.hostgroup, dir.display());
    } else {
        println!(
            "CA for {} already exists in {} (use --force to replace it)",
            a.hostgroup,
            dir.display()
        );
    }
    println!("Certificate: {}", Ca::cert_path(&dir).display());
    Ok(0)
}

/// `PREFIX.crt` and `PREFIX.key` for `issue`.
fn out_paths(out: Option<&Path>, host: &str) -> (PathBuf, PathBuf) {
    let safe: String = host
        .chars()
        .map(|c| if c == '/' || c == ':' { '_' } else { c })
        .collect();
    let prefix = match out {
        Some(p) if p.is_dir() => p.join(&safe),
        Some(p) => p.to_path_buf(),
        None => PathBuf::from(&safe),
    };
    let with = |ext: &str| {
        let mut s = prefix.clone().into_os_string();
        s.push(ext);
        PathBuf::from(s)
    };
    (with(".crt"), with(".key"))
}

fn issue(a: &IssueArgs) -> anyhow::Result<i32> {
    valid_group(&a.hostgroup)?;
    if a.days <= 0 {
        bail!("--days must be positive");
    }
    let dir = ca_dir(&a.dir.state_dir, &a.hostgroup);
    let ca = Ca::load(&dir)?.with_context(|| {
        format!(
            "no CA for host group {} in {}; run `dicer ca init --hostgroup {}` or start the daemon with `ca: {{generate: true}}`",
            a.hostgroup,
            dir.display(),
            a.hostgroup
        )
    })?;
    let (cert, key) = ca.issue(&a.host, a.days)?;
    let (crt_path, key_path) = out_paths(a.out.as_deref(), &a.host);
    write_new(&key_path, key.as_bytes(), 0o600)?;
    write_new(&crt_path, cert.as_bytes(), 0o644)?;
    println!("Certificate: {}", crt_path.display());
    println!("Key:         {}", key_path.display());
    Ok(0)
}

/// Writes a file, replacing an existing one, with `mode` from the start.
fn write_new(path: &Path, data: &[u8], mode: u32) -> anyhow::Result<()> {
    use std::io::Write;
    let _ = std::fs::remove_file(path);
    let mut f = std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(mode)
        .open(path)
        .with_context(|| format!("create {}", path.display()))?;
    f.write_all(data)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn output_paths() {
        let d = tempfile::tempdir().unwrap();
        assert_eq!(
            out_paths(Some(Path::new("server")), "1.2.3.4"),
            ("server.crt".into(), "server.key".into())
        );
        assert_eq!(
            out_paths(Some(d.path()), "a.example"),
            (
                d.path().join("a.example.crt"),
                d.path().join("a.example.key")
            )
        );
        assert_eq!(
            out_paths(None, "fe80::1"),
            ("fe80__1.crt".into(), "fe80__1.key".into())
        );
    }

    #[test]
    fn init_then_issue() {
        let d = tempfile::tempdir().unwrap();
        let state = StateDir {
            state_dir: d.path().join("state"),
        };
        init(&InitArgs {
            hostgroup: "demo".into(),
            force: false,
            dir: StateDir {
                state_dir: state.state_dir.clone(),
            },
        })
        .unwrap();
        issue(&IssueArgs {
            hostgroup: "demo".into(),
            host: "192.168.137.1".into(),
            out: Some(d.path().join("server")),
            days: 30,
            dir: state,
        })
        .unwrap();
        assert!(
            std::fs::read_to_string(d.path().join("server.crt"))
                .unwrap()
                .contains("BEGIN CERTIFICATE")
        );
        assert!(d.path().join("server.key").exists());
        assert!(
            issue(&IssueArgs {
                hostgroup: "other".into(),
                host: "x".into(),
                out: Some(d.path().join("x")),
                days: 30,
                dir: StateDir {
                    state_dir: d.path().join("state"),
                },
            })
            .is_err()
        );
    }
}
