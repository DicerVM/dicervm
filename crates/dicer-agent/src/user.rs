//! Resolve which user a request runs as.
//!
//! An absent `uid` means "the guest's default non-root user" (SlicerVM images use
//! `ubuntu`); `uid=0` means root.

use nix::unistd::{Gid, Uid, User};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone)]
pub struct RunAs {
    pub uid: u32,
    pub gid: u32,
    pub name: String,
    pub home: PathBuf,
    pub shell: PathBuf,
}

impl RunAs {
    fn from_user(u: User) -> Self {
        Self {
            uid: u.uid.as_raw(),
            gid: u.gid.as_raw(),
            name: u.name,
            home: u.dir,
            shell: u.shell,
        }
    }

    /// Is this the same identity the agent itself runs as (no setuid needed)?
    pub fn is_self(&self) -> bool {
        self.uid == Uid::current().as_raw() && self.gid == Gid::current().as_raw()
    }
}

/// The configured default user: `$DICER_DEFAULT_USER`, then `ubuntu`, then the
/// first account with uid >= 1000, then the agent's own user.
pub fn default_user() -> RunAs {
    if let Ok(name) = std::env::var("DICER_DEFAULT_USER")
        && let Ok(Some(u)) = User::from_name(&name)
    {
        return RunAs::from_user(u);
    }
    if let Ok(Some(u)) = User::from_name("ubuntu") {
        return RunAs::from_user(u);
    }
    for uid in 1000..1010 {
        if let Ok(Some(u)) = User::from_uid(Uid::from_raw(uid)) {
            return RunAs::from_user(u);
        }
    }
    current_user()
}

pub fn current_user() -> RunAs {
    match User::from_uid(Uid::current()) {
        Ok(Some(u)) => RunAs::from_user(u),
        _ => RunAs {
            uid: Uid::current().as_raw(),
            gid: Gid::current().as_raw(),
            name: std::env::var("USER").unwrap_or_else(|_| "root".into()),
            home: std::env::var_os("HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|| "/".into()),
            shell: "/bin/sh".into(),
        },
    }
}

/// Resolve `uid`/`gid` query parameters into a user.
pub fn resolve(uid: Option<u32>, gid: Option<u32>) -> RunAs {
    // An unprivileged agent (development, the local runtime) can only run as itself.
    // Its home is $HOME when set, so a development agent can be given a
    // home of its own.
    if !Uid::current().is_root() {
        let mut who = current_user();
        if let Some(h) = std::env::var_os("HOME").filter(|h| !h.is_empty()) {
            who.home = h.into();
        }
        return who;
    }
    let mut who = match uid {
        None => default_user(),
        Some(uid) => match User::from_uid(Uid::from_raw(uid)) {
            Ok(Some(u)) => RunAs::from_user(u),
            _ => RunAs {
                uid,
                gid: gid.unwrap_or(uid),
                name: uid.to_string(),
                home: "/".into(),
                shell: "/bin/sh".into(),
            },
        },
    };
    if let Some(gid) = gid {
        who.gid = gid;
    }
    who
}

/// Expand a leading `~` to `home`.
pub fn expand_tilde(path: &str, home: &Path) -> PathBuf {
    if path == "~" {
        home.to_path_buf()
    } else if let Some(rest) = path.strip_prefix("~/") {
        home.join(rest)
    } else {
        PathBuf::from(path)
    }
}
