//! Spawning guest processes as a given user.

use crate::user::{self, RunAs};
use dicer_types::exec::ExecQuery;
use nix::unistd::{Gid, Uid};
use std::{ffi::CString, process::Stdio};
use tokio::process::{Child, Command};

pub const DEFAULT_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// Quote one argument for a POSIX shell.
pub fn shell_quote(s: &str) -> String {
    if !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./=:,+@%".contains(&b))
    {
        return s.to_string();
    }
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The command line handed to `<shell> -lc`: `cmd` verbatim (so callers can use
/// pipes and `$VARS`), followed by the quoted args.
pub fn command_line(q: &ExecQuery) -> String {
    std::iter::once(q.cmd.clone())
        .chain(q.args.iter().map(|a| shell_quote(a)))
        .collect::<Vec<_>>()
        .join(" ")
}

/// Build the command for an exec request. `shell` set → `<shell> -lc "<cmd args…>"`,
/// otherwise the program is executed directly.
pub fn build(q: &ExecQuery, who: &RunAs) -> Command {
    let mut cmd = if q.shell.is_empty() {
        let mut c = Command::new(&q.cmd);
        c.args(&q.args);
        c
    } else {
        let mut c = Command::new(&q.shell);
        c.arg("-lc").arg(command_line(q));
        c
    };
    cmd.env_clear()
        .env("PATH", DEFAULT_PATH)
        .env("HOME", &who.home)
        .env("USER", &who.name)
        .env("LOGNAME", &who.name)
        .env("SHELL", &who.shell)
        .env("LANG", "C.UTF-8");
    for kv in &q.env {
        if let Some((k, v)) = kv.split_once('=') {
            cmd.env(k, v);
        }
    }
    let cwd = if q.cwd.is_empty() {
        who.home.clone()
    } else {
        user::expand_tilde(&q.cwd, &who.home)
    };
    if cwd.is_dir() {
        cmd.current_dir(cwd);
    } else if !q.cwd.is_empty() {
        // Let the spawn fail with a clear error, like Slicer does.
        cmd.current_dir(cwd);
    }
    drop_privileges(&mut cmd, who);
    cmd
}

/// Returns a `pre_exec` hook that switches to `who` (and, if `new_session`, calls
/// `setsid`). Supplementary groups are looked up here, before fork, because
/// `getgrouplist` is not async-signal-safe.
pub fn switch_user_hook(
    who: &RunAs,
    new_session: bool,
) -> impl FnMut() -> std::io::Result<()> + Send + Sync + 'static {
    let switch = !who.is_self() && Uid::current().is_root();
    let groups: Vec<Gid> = if switch {
        CString::new(who.name.clone())
            .ok()
            .and_then(|n| nix::unistd::getgrouplist(&n, Gid::from_raw(who.gid)).ok())
            .unwrap_or_else(|| vec![Gid::from_raw(who.gid)])
    } else {
        Vec::new()
    };
    let (uid, gid) = (Uid::from_raw(who.uid), Gid::from_raw(who.gid));
    move || {
        if new_session {
            nix::unistd::setsid().map_err(std::io::Error::from)?;
        }
        if switch {
            nix::unistd::setgroups(&groups).map_err(std::io::Error::from)?;
            nix::unistd::setgid(gid).map_err(std::io::Error::from)?;
            nix::unistd::setuid(uid).map_err(std::io::Error::from)?;
        }
        Ok(())
    }
}

/// Put the child in its own session (so its process group can be signalled) and
/// switch to `who`.
pub fn drop_privileges(cmd: &mut Command, who: &RunAs) {
    let hook = switch_user_hook(who, true);
    // SAFETY: the hook only makes async-signal-safe syscalls.
    unsafe {
        cmd.pre_exec(hook);
    }
}

/// Spawn with piped stdout/stderr; stdin is piped only if requested.
pub fn spawn(q: &ExecQuery, who: &RunAs, stdin: bool) -> std::io::Result<Child> {
    let mut cmd = build(q, who);
    cmd.stdin(if stdin { Stdio::piped() } else { Stdio::null() })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(false);
    cmd.spawn()
}

/// Decode an exit status into `(exit_code, signal_name)`. A signal death reports
/// `128 + signo`, as shells do.
pub fn decode_status(status: std::process::ExitStatus) -> (i32, String) {
    use std::os::unix::process::ExitStatusExt;
    if let Some(code) = status.code() {
        (code, String::new())
    } else if let Some(sig) = status.signal() {
        let name = nix::sys::signal::Signal::try_from(sig)
            .map(|s| s.as_str().trim_start_matches("SIG").to_string())
            .unwrap_or_else(|_| sig.to_string());
        (128 + sig, name)
    } else {
        (-1, String::new())
    }
}

/// Parse a signal name (`TERM`, `SIGTERM`, `15`).
pub fn parse_signal(s: &str) -> Option<nix::sys::signal::Signal> {
    use nix::sys::signal::Signal;
    if s.is_empty() {
        return Some(Signal::SIGTERM);
    }
    if let Ok(n) = s.parse::<i32>() {
        return Signal::try_from(n).ok();
    }
    let up = s.to_ascii_uppercase();
    let full = if up.starts_with("SIG") {
        up
    } else {
        format!("SIG{up}")
    };
    full.parse().ok()
}

/// Map a launch error to the exit code a shell would report.
pub fn launch_error_code(e: &std::io::Error) -> i32 {
    match e.kind() {
        std::io::ErrorKind::NotFound => 127,
        std::io::ErrorKind::PermissionDenied => 126,
        _ => 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quoting() {
        assert_eq!(shell_quote("abc"), "abc");
        assert_eq!(shell_quote("a b"), "'a b'");
        assert_eq!(shell_quote("it's"), r"'it'\''s'");
        assert_eq!(shell_quote(""), "''");
    }

    #[test]
    fn signals() {
        use nix::sys::signal::Signal;
        assert_eq!(parse_signal("TERM"), Some(Signal::SIGTERM));
        assert_eq!(parse_signal("SIGKILL"), Some(Signal::SIGKILL));
        assert_eq!(parse_signal("9"), Some(Signal::SIGKILL));
        assert_eq!(parse_signal("nope"), None);
    }
}
