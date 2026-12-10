//! Small guest operations over the exec and cp APIs.

use super::super::{
    client::{Client, query, seg},
    exec::frame_data,
};
use super::spec::Install;
use anyhow::{Context, bail};
use dicer_types::{cp::SEMANTICS_V1, exec::ExecFrame};
use reqwest::Method;

/// Output of a command run to completion.
pub struct Output {
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

impl Output {
    /// Fail with the command's output unless it exited 0.
    pub fn check(self, what: &str) -> anyhow::Result<Self> {
        if self.code != 0 {
            let detail = [self.stderr.trim(), self.stdout.trim()]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            bail!("{what} failed (exit code {}): {detail}", self.code);
        }
        Ok(self)
    }
}

/// Run a bash script in the guest and collect its output.
pub async fn sh(
    c: &Client,
    host: &str,
    uid: Option<u32>,
    script: &str,
    env: &[String],
) -> anyhow::Result<Output> {
    let uid = uid.map(|u| u.to_string());
    let mut q: Vec<(&str, &str)> = vec![
        ("cmd", "/bin/bash"),
        ("args", "-c"),
        ("args", script),
        ("stdio", "base64"),
    ];
    q.extend(env.iter().map(|e| ("env", e.as_str())));
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    let res = c
        .send(c.request(Method::POST, &format!("/vm/{}/exec{}", seg(host), query(q))))
        .await?;
    let body = res.bytes().await.context("read exec output")?;
    let (mut out, mut err) = (Vec::new(), Vec::new());
    let mut code = None;
    for line in body.split(|&b| b == b'\n') {
        let line = line.trim_ascii();
        if line.is_empty() {
            continue;
        }
        let f: ExecFrame = serde_json::from_slice(line)
            .with_context(|| format!("bad frame: {}", String::from_utf8_lossy(line)))?;
        match f.kind.as_str() {
            "stdout" if !f.data.is_empty() => out.extend(frame_data(&f, &f.data)?),
            "stderr" if !f.data.is_empty() => err.extend(frame_data(&f, &f.data)?),
            _ => {}
        }
        if !f.stdout.is_empty() {
            out.extend(frame_data(&f, &f.stdout)?);
        }
        if !f.stderr.is_empty() {
            err.extend(frame_data(&f, &f.stderr)?);
        }
        if f.is_terminal() {
            if !f.error.is_empty() {
                err.extend_from_slice(f.error.as_bytes());
            }
            code = Some(if f.exit_code == 0 && !f.error.is_empty() {
                1
            } else {
                f.exit_code
            });
        }
    }
    Ok(Output {
        code: code.context("the connection closed before the command exited")?,
        stdout: String::from_utf8_lossy(&out).into_owned(),
        stderr: String::from_utf8_lossy(&err).into_owned(),
    })
}

/// Write a file in the guest (parents are created, owned by the user).
pub async fn put_file(
    c: &Client,
    host: &str,
    uid: Option<u32>,
    path: &str,
    data: Vec<u8>,
    mode: u32,
) -> anyhow::Result<()> {
    let name = path.rsplit('/').next().unwrap_or(path).to_string();
    let perms = format!("{mode:04o}");
    let uid = uid.map(|u| u.to_string());
    let mut q: Vec<(&str, &str)> = vec![
        ("path", path),
        ("mode", "cp-v1-binary"),
        ("copy_semantics", SEMANTICS_V1),
        ("source_name", &name),
        ("source_type", "file"),
        ("permissions", &perms),
    ];
    if let Some(u) = &uid {
        q.push(("uid", u));
    }
    let len = data.len();
    let rb = c
        .request(Method::POST, &format!("/vm/{}/cp{}", seg(host), query(q)))
        .header("content-type", "application/octet-stream")
        .header("content-length", len.to_string())
        .body(data);
    c.send(rb).await.with_context(|| format!("write {path}"))?;
    Ok(())
}

/// Single-quote for bash.
pub fn quote(s: &str) -> String {
    format!("'{}'", s.replace('\'', r"'\''"))
}

/// The guest user's home directory.
pub async fn home(c: &Client, host: &str, uid: Option<u32>) -> anyhow::Result<String> {
    let out = sh(c, host, uid, r#"printf %s "$HOME""#, &[])
        .await?
        .check("find the guest user's home")?;
    let h = out.stdout.trim().to_string();
    if !h.starts_with('/') {
        bail!("the guest user has no home directory ({h:?})");
    }
    Ok(h)
}

/// Root script that installs the agent unless it is already there.
pub fn install_script(install: Install, binary: &str) -> Option<String> {
    let skip = format!("command -v {binary} >/dev/null 2>&1 && exit 0\n");
    match install {
        Install::None => None,
        Install::Arkade(tool) => Some(format!(
            "set -e\n{skip}\
             if ! command -v arkade >/dev/null 2>&1; then curl -fsSL https://get.arkade.dev | sh; fi\n\
             arkade get {tool} --path /usr/local/bin --progress=false\n\
             command -v {binary} >/dev/null\n"
        )),
        Install::PiRelease => Some(format!(
            "set -e\n{skip}\
             case \"$(uname -m)\" in aarch64|arm64) a=arm64 ;; *) a=x64 ;; esac\n\
             t=$(mktemp -d)\n\
             curl -fsSL -o \"$t/pi.tar.gz\" \"https://github.com/earendil-works/pi/releases/latest/download/pi-linux-$a.tar.gz\"\n\
             rm -rf /usr/local/lib/pi && mkdir -p /usr/local/lib/pi\n\
             tar -xzf \"$t/pi.tar.gz\" -C /usr/local/lib/pi --strip-components=1\n\
             ln -sf /usr/local/lib/pi/pi /usr/local/bin/pi\n\
             rm -rf \"$t\"\n"
        )),
    }
}

pub const TMUX_INSTALL: &str = "command -v tmux >/dev/null 2>&1 && exit 0\n\
     export DEBIAN_FRONTEND=noninteractive\n\
     apt-get update -qq && apt-get install -y -qq tmux >/dev/null\n";

/// Git settings that are copied to the guest: identity and harmless
/// preferences. Never credentials, url rewrites, includes, hooks or
/// signing.
const GIT_KEYS: &[&str] = &[
    "user.name",
    "user.email",
    "init.defaultbranch",
    "pull.rebase",
    "pull.ff",
    "push.default",
    "push.autosetupremote",
    "fetch.prune",
    "rebase.autostash",
    "rebase.autosquash",
    "rebase.updaterefs",
    "merge.conflictstyle",
    "diff.algorithm",
    "diff.colormoved",
    "color.ui",
    "core.autocrlf",
    "core.whitespace",
    "rerere.enabled",
    "branch.sort",
    "tag.sort",
    "column.ui",
    "help.autocorrect",
    "commit.verbose",
    "log.date",
];

/// The host's global git settings from [`GIT_KEYS`] as a `.gitconfig`, or
/// None when there are none (or no git).
pub fn host_gitconfig() -> Option<String> {
    let out = std::process::Command::new("git")
        .args(["config", "--global", "-z", "--list"])
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    gitconfig_from_list(&String::from_utf8_lossy(&out.stdout))
}

fn gitconfig_from_list(list: &str) -> Option<String> {
    let mut sections: Vec<(String, Vec<(String, String)>)> = vec![];
    for entry in list.split('\0') {
        let (key, value) = entry.split_once('\n').unwrap_or((entry, "true"));
        let key = key.to_ascii_lowercase();
        if !GIT_KEYS.contains(&key.as_str()) {
            continue;
        }
        let Some((section, name)) = key.split_once('.') else {
            continue;
        };
        let esc = value
            .replace('\\', "\\\\")
            .replace('"', "\\\"")
            .replace('\n', "\\n")
            .replace('\t', "\\t");
        let item = (name.to_string(), format!("\"{esc}\""));
        match sections.iter_mut().find(|(s, _)| s == section) {
            Some((_, items)) => {
                // Later entries win, as in git.
                items.retain(|(n, _)| n != name);
                items.push(item);
            }
            None => sections.push((section.to_string(), vec![item])),
        }
    }
    if sections.is_empty() {
        return None;
    }
    let mut s = String::from("# Copied from the host by dicer.\n");
    for (section, items) in sections {
        s.push_str(&format!("[{section}]\n"));
        for (n, v) in items {
            s.push_str(&format!("\t{n} = {v}\n"));
        }
    }
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gitconfig_filters_and_escapes() {
        let list = "user.name\nA \"B\"\0user.email\na@b\0credential.helper\nstore\0\
                    url.git@github.com:.insteadof\nhttps://github.com/\0init.defaultBranch\nmain\0\
                    commit.gpgsign\ntrue\0user.name\nC\0";
        let s = gitconfig_from_list(list).unwrap();
        assert!(
            s.contains("[user]\n\temail = \"a@b\"\n\tname = \"C\"\n"),
            "{s}"
        );
        assert!(s.contains("[init]\n\tdefaultbranch = \"main\""), "{s}");
        assert!(!s.contains("credential") && !s.contains("insteadof") && !s.contains("gpg"));
        assert_eq!(gitconfig_from_list("core.sshcommand\nssh -i k\0"), None);
        assert_eq!(quote("a'b"), r"'a'\''b'");
    }
}
