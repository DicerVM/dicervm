//! End-to-end tests of the `dicer` client commands against a daemon started
//! with the `local` runtime on a Unix socket.

use std::{
    io::{BufRead, BufReader, Read, Write},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    time::{Duration, Instant},
};

const BIN: &str = env!("CARGO_BIN_EXE_dicer");

struct Daemon {
    dir: tempfile::TempDir,
    child: Child,
}

impl Drop for Daemon {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Daemon {
    fn start() -> Self {
        Self::start_with("      count: 0\n", "", &[])
    }

    /// `group` and `top` are YAML lines added to the host group and to
    /// `config:`; `env` is set for the daemon.
    fn start_with(group: &str, top: &str, env: &[(&str, &str)]) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("api.sock");
        let cfg = dir.path().join("dicer.yaml");
        std::fs::write(
            &cfg,
            format!(
                "config:\n  host_groups:\n    - name: sbox\n{group}      vcpu: 2\n      ram_gb: 2\n{top}  api:\n    socket: {}\n",
                sock.display()
            ),
        )
        .unwrap();
        let p = dir.path();
        let log = std::fs::File::create(p.join("daemon.log")).unwrap();
        let child = Command::new(BIN)
            .envs(env.iter().copied())
            .arg("up")
            .arg("--runtime=local")
            .arg("--state-dir")
            .arg(p.join("state"))
            .arg("--run-dir")
            .arg(p.join("run"))
            .arg("--log-dir")
            .arg(p.join("log"))
            .arg(&cfg)
            .stdin(Stdio::null())
            .stdout(log.try_clone().unwrap())
            .stderr(log)
            .spawn()
            .unwrap();
        let d = Daemon { dir, child };
        let deadline = Instant::now() + Duration::from_secs(30);
        while !d.cmd(&["info"]).status.success() {
            assert!(Instant::now() < deadline, "daemon did not start");
            std::thread::sleep(Duration::from_millis(100));
        }
        d
    }

    fn path(&self) -> &Path {
        self.dir.path()
    }

    fn command(&self, args: &[&str]) -> Command {
        let mut c = Command::new(BIN);
        c.args(args)
            .env("DICER_URL", self.path().join("api.sock"))
            .env_remove("DICER_TOKEN")
            .env_remove("DICER_TOKEN_FILE")
            .env_remove("SLICER_URL")
            .env_remove("SLICER_TOKEN")
            .env_remove("SLICER_TOKEN_FILE")
            .stdin(Stdio::null());
        c
    }

    fn cmd(&self, args: &[&str]) -> Output {
        self.command(args).output().unwrap()
    }

    /// Run a command that must succeed; returns stdout.
    fn ok(&self, args: &[&str]) -> String {
        let out = self.cmd(args);
        assert!(
            out.status.success(),
            "dicer {args:?} failed: {}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn json(&self, args: &[&str]) -> serde_json::Value {
        serde_json::from_str(&self.ok(args)).unwrap()
    }

    /// Create a VM with a friendly name and wait for its agent.
    fn add(&self, name: &str) -> String {
        let v = self.json(&["vm", "add", "sbox", "--name", name, "--wait", "--json"]);
        v["hostname"].as_str().unwrap().to_string()
    }
}

fn path_str(p: &Path) -> &str {
    p.to_str().unwrap()
}

#[test]
fn vm_add_list_describe_exec_tag_delete() {
    let d = Daemon::start();
    let host = d.add("dev");
    assert!(host.starts_with("sbox-"));

    // Without a group the only one is used; --quiet prints the hostname.
    let other = d.ok(&["vm", "launch", "--tag", "role=b", "--rm", "-q"]);
    assert!(other.trim().starts_with("sbox-"));

    let list = d.json(&["vm", "list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 2);
    let filtered = d.json(&["ls", "--tag", "name=dev", "--json"]);
    assert_eq!(filtered[0]["hostname"], host.as_str());
    let table = d.ok(&["ls"]);
    assert!(table.starts_with("AGE"), "{table}");
    assert!(table.contains(&host) && table.contains("dev"));

    // Friendly name resolution.
    let desc = d.json(&["vm", "describe", "dev", "--json"]);
    assert_eq!(desc["hostname"], host.as_str());
    assert_eq!(desc["status"], "Running");
    d.ok(&["vm", "health", "dev"]);

    // Output streams and exit codes.
    let out = d.cmd(&["vm", "exec", "dev", "--", "echo out; echo err >&2; exit 7"]);
    assert_eq!(out.status.code(), Some(7));
    assert!(String::from_utf8_lossy(&out.stdout).contains("out"));
    assert!(String::from_utf8_lossy(&out.stderr).contains("err"));
    assert_eq!(
        d.ok(&["vm", "exec", &host, "--shell", "", "echo", "a  b", "-n"]),
        "a  b -n\n"
    );
    let out = d.cmd(&[
        "vm",
        "exec",
        "dev",
        "--shell",
        "",
        "--",
        "/nonexistent-binary",
    ]);
    assert_eq!(out.status.code(), Some(127), "{out:?}");
    assert_eq!(
        d.ok(&[
            "vm", "exec", "dev", "--shell", "", "--env", "FOO=bar", "printenv", "FOO"
        ]),
        "bar\n"
    );

    // stdin from a file is attached automatically.
    let input = d.path().join("input.txt");
    std::fs::write(&input, "from-file\n").unwrap();
    let out = d
        .command(&["vm", "exec", "dev", "--shell", "", "cat"])
        .stdin(std::fs::File::open(&input).unwrap())
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&out.stdout), "from-file\n");

    // A pipe with --stdin streams while the command runs.
    let mut child = d
        .command(&[
            "vm", "exec", "dev", "--stdin", "--shell", "", "--", "tr", "a-z", "A-Z",
        ])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut w = child.stdin.take().unwrap();
    w.write_all(b"piped data\n").unwrap();
    drop(w);
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert_eq!(String::from_utf8_lossy(&out.stdout), "PIPED DATA\n");

    // Tags.
    d.ok(&[
        "vm",
        "tag",
        "add",
        "dev",
        "--tag",
        "owner=alex",
        "--tag",
        "x=1",
    ]);
    d.ok(&["vm", "tag", "remove", "dev", "--tag", "x=1"]);
    let tags = d.ok(&["vm", "tag", "list", "dev"]);
    assert!(
        tags.contains("owner=alex") && !tags.contains("x=1"),
        "{tags}"
    );
    d.ok(&["vm", "tag", "replace", "dev", "--tag", "purpose=docs"]);
    let tags = d.json(&["vm", "tag", "list", "dev", "--json"]);
    let mut tags: Vec<&str> = tags["tags"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t.as_str().unwrap())
        .collect();
    tags.sort();
    assert_eq!(tags, ["name=dev", "purpose=docs"]);
    d.ok(&["vm", "tag", "name", "dev", "renamed"]);
    assert_eq!(
        d.ok(&["vm", "exec", "renamed", "--shell", "", "echo", "hi"]),
        "hi\n"
    );

    // Duplicate names are rejected before anything is created.
    let dup = d.cmd(&["vm", "add", "sbox", "--name", "renamed"]);
    assert!(!dup.status.success());

    // Unknown VMs fail.
    let missing = d.cmd(&["vm", "exec", "nope", "--", "true"]);
    assert!(!missing.status.success());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("not found"));

    d.ok(&["vm", "delete", "renamed"]);
    d.ok(&["vm", "delete", other.trim(), "sbox"]);
    assert_eq!(d.json(&["vm", "list", "--json"]), serde_json::json!([]));
}

#[test]
fn cp_both_directions() {
    let d = Daemon::start();
    d.add("cp");
    let base = d.path().join("cp");
    let local = base.join("local");
    let remote = base.join("remote");
    let back = base.join("back");
    std::fs::create_dir_all(local.join("proj/sub")).unwrap();
    std::fs::create_dir_all(&remote).unwrap();
    std::fs::create_dir_all(&back).unwrap();
    std::fs::write(local.join("one.txt"), "one\n").unwrap();
    std::fs::write(local.join("proj/a.txt"), "a\n").unwrap();
    std::fs::write(local.join("proj/sub/b.txt"), "b\n").unwrap();
    std::fs::write(local.join("proj/skip.log"), "x\n").unwrap();

    // File to an exact path, then into an existing directory.
    let exact = remote.join("exact.txt");
    d.ok(&[
        "vm",
        "cp",
        path_str(&local.join("one.txt")),
        &format!("cp:{}", exact.display()),
        "--permissions",
        "0755",
    ]);
    assert_eq!(std::fs::read_to_string(&exact).unwrap(), "one\n");
    use std::os::unix::fs::PermissionsExt;
    assert_eq!(
        std::fs::metadata(&exact).unwrap().permissions().mode() & 0o777,
        0o755
    );
    d.ok(&[
        "cp",
        path_str(&local.join("one.txt")),
        &format!("cp:{}", remote.display()),
    ]);
    assert!(remote.join("one.txt").is_file());

    // Directory upload keeps its name inside an existing directory.
    d.ok(&[
        "cp",
        "-r",
        path_str(&local.join("proj")),
        &format!("cp:{}", remote.display()),
        "--exclude",
        "*.log",
    ]);
    assert_eq!(
        std::fs::read_to_string(remote.join("proj/sub/b.txt")).unwrap(),
        "b\n"
    );
    assert!(!remote.join("proj/skip.log").exists());

    // Directory download: into a new path, then into an existing directory.
    let fresh = back.join("fresh");
    d.ok(&[
        "cp",
        "-r",
        &format!("cp:{}", remote.join("proj").display()),
        path_str(&fresh),
    ]);
    assert_eq!(std::fs::read_to_string(fresh.join("a.txt")).unwrap(), "a\n");
    d.ok(&[
        "vm",
        "cp",
        "-r",
        &format!("cp:{}", remote.join("proj").display()),
        path_str(&back),
    ]);
    assert_eq!(
        std::fs::read_to_string(back.join("proj/sub/b.txt")).unwrap(),
        "b\n"
    );

    // File download into a directory and to an exact path.
    d.ok(&["cp", &format!("cp:{}", exact.display()), path_str(&back)]);
    assert_eq!(
        std::fs::read_to_string(back.join("exact.txt")).unwrap(),
        "one\n"
    );
    d.ok(&[
        "cp",
        "--mode",
        "binary",
        &format!("cp:{}", exact.display()),
        path_str(&back.join("renamed.txt")),
    ]);
    assert_eq!(
        std::fs::read_to_string(back.join("renamed.txt")).unwrap(),
        "one\n"
    );

    // Missing remote paths fail.
    let out = d.cmd(&["cp", "cp:/nonexistent/x", path_str(&back)]);
    assert!(!out.status.success());
}

#[test]
fn bg_exec_flow() {
    let d = Daemon::start();
    d.add("bg");
    let started = d.json(&[
        "vm",
        "bg",
        "exec",
        "bg",
        "--json",
        "--",
        "sh",
        "-c",
        "echo one; echo two; exit 4",
    ]);
    let id = started["exec_id"].as_str().unwrap().to_string();
    assert!(id.starts_with("ex_"));
    let waited = d.json(&["bg", "wait", "bg", &id, "--timeout", "20s", "--json"]);
    assert_eq!(waited["exit_code"], 4);
    assert_eq!(d.ok(&["bg", "logs", "bg", &id]), "one\ntwo\n");
    let list = d.json(&["bg", "list", "bg", "--json"]);
    assert_eq!(list[0]["exec_id"], id.as_str());
    let info = d.json(&["bg", "info", "bg", &id]);
    assert_eq!(info["running"], false);
    d.ok(&["bg", "remove", "bg", &id]);
    assert!(!d.cmd(&["bg", "info", "bg", &id]).status.success());

    // --follow streams and exits with the command's code (explicit form).
    let out = d.cmd(&[
        "bg",
        "exec",
        "bg",
        "--follow",
        "-c",
        "sh",
        "-a",
        "-c",
        "-a",
        "echo followed; exit 3",
    ]);
    assert_eq!(out.status.code(), Some(3));
    assert_eq!(String::from_utf8_lossy(&out.stdout), "followed\n");

    // Kill a long-running command.
    let started = d.json(&["bg", "exec", "bg", "--json", "--", "sleep", "60"]);
    let id = started["exec_id"].as_str().unwrap();
    d.ok(&["bg", "kill", "bg", id, "--grace", "1s"]);
    let waited = d.json(&["bg", "wait", "bg", id, "--timeout", "20s", "--json"]);
    assert_eq!(waited["running"], false);

    // A quoted shell string without --shell is rejected.
    assert!(
        !d.cmd(&["bg", "exec", "bg", "--", "echo hi"])
            .status
            .success()
    );
}

#[test]
fn secrets() {
    let d = Daemon::start();
    d.ok(&["secret", "create", "lit", "--from-literal", "value-1"]);
    let file = d.path().join("s.txt");
    std::fs::write(&file, "from-file").unwrap();
    d.ok(&[
        "secret",
        "create",
        "fromfile",
        "--from-file",
        path_str(&file),
        "--permissions",
        "0644",
        "--uid",
        "1000",
    ]);
    let mut child = d
        .command(&["secret", "create", "piped"])
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"stdin-value")
        .unwrap();
    assert!(child.wait().unwrap().success());
    // Duplicates are rejected.
    assert!(
        !d.cmd(&["secret", "create", "lit", "--from-literal", "x"])
            .status
            .success()
    );

    let names = d.ok(&["secret", "list"]);
    assert!(names.contains("lit") && names.contains("fromfile") && names.contains("piped"));
    let list = d.json(&["secret", "list", "--json"]);
    let find = |n: &str| {
        list.as_array()
            .unwrap()
            .iter()
            .find(|s| s["name"] == n)
            .cloned()
            .unwrap()
    };
    assert_eq!(find("lit")["size"], 7);
    assert_eq!(find("fromfile")["permissions"], "0644");
    assert_eq!(find("fromfile")["uid"], 1000);
    assert_eq!(find("piped")["size"], 11);

    // Update keeps ownership unless given.
    d.ok(&["secret", "update", "fromfile", "--from-literal", "new"]);
    let list = d.json(&["secret", "list", "--json"]);
    let s = list
        .as_array()
        .unwrap()
        .iter()
        .find(|s| s["name"] == "fromfile")
        .unwrap();
    assert_eq!(s["size"], 3);
    assert_eq!(s["uid"], 1000);
    let verbose = d.ok(&["secret", "list", "-v"]);
    assert!(verbose.contains("PERMISSIONS"));

    d.ok(&["secret", "remove", "lit"]);
    assert!(!d.ok(&["secret", "list"]).contains("lit\n"));
}

#[test]
fn forward_tcp() {
    let d = Daemon::start();
    d.add("fw");
    // An echo server standing in for a service in the guest.
    let server = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = server.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for conn in server.incoming() {
            let Ok(mut conn) = conn else { continue };
            std::thread::spawn(move || {
                let mut buf = [0u8; 1024];
                while let Ok(n) = conn.read(&mut buf) {
                    if n == 0 || conn.write_all(&buf[..n]).is_err() {
                        break;
                    }
                }
            });
        }
    });
    let sock = d.path().join("fw.sock");
    let mut child = d
        .command(&[
            "vm",
            "forward",
            "fw",
            "-L",
            &format!("0:127.0.0.1:{port}"),
            "-L",
            &format!("{}:127.0.0.1:{port}", sock.display()),
        ])
        .stdout(Stdio::piped())
        .spawn()
        .unwrap();
    let mut lines = BufReader::new(child.stdout.take().unwrap()).lines();
    let first = lines.next().unwrap().unwrap();
    let second = lines.next().unwrap().unwrap();
    assert!(second.contains("fw.sock"), "{second}");
    let addr = first
        .split_whitespace()
        .nth(1)
        .expect("listen address")
        .to_string();

    for _ in 0..2 {
        let mut c = std::net::TcpStream::connect(&addr).unwrap();
        c.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
        c.write_all(b"ping\n").unwrap();
        let mut buf = [0u8; 5];
        c.read_exact(&mut buf).unwrap();
        assert_eq!(&buf, b"ping\n");
    }
    let mut u = std::os::unix::net::UnixStream::connect(&sock).unwrap();
    u.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    u.write_all(b"unix\n").unwrap();
    let mut buf = [0u8; 5];
    u.read_exact(&mut buf).unwrap();
    assert_eq!(&buf, b"unix\n");

    let _ = child.kill();
    let _ = child.wait();
}

#[test]
fn shell_with_piped_input() {
    let d = Daemon::start();
    d.add("sh");
    let mut child = d
        .command(&["shell", "sh", "--shell", "/bin/sh"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(b"echo shell-$((40+2))\nexit\n")
        .unwrap();
    let out = child.wait_with_output().unwrap();
    assert!(out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stdout).contains("shell-42"),
        "{}",
        String::from_utf8_lossy(&out.stdout)
    );
}

#[test]
fn shell_bootstrap_and_exec_tty() {
    let d = Daemon::start();
    d.add("tty");
    let out = d.cmd(&[
        "shell",
        "tty",
        "--shell",
        "/bin/sh",
        "--bootstrap",
        "echo boot-$((40+2)); exit",
    ]);
    assert!(out.status.success());
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("boot-42"), "{stdout}");

    let out = d.cmd(&[
        "vm",
        "exec",
        "tty",
        "--tty",
        "--env",
        "FOO=bar",
        "--",
        "test -t 1 && echo is-a-tty $FOO; exit 3",
    ]);
    assert_eq!(out.status.code(), Some(3));
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("is-a-tty bar"), "{stdout}");

    // Without --tty, stdout is a pipe.
    let out = d.cmd(&["vm", "exec", "tty", "--", "test -t 1 || echo not-a-tty"]);
    assert!(String::from_utf8_lossy(&out.stdout).contains("not-a-tty"));

    let out = d.cmd(&["vm", "exec", "tty", "-t", "--shell", "", "/no/such/prog"]);
    assert_eq!(out.status.code(), Some(127), "{out:?}");
}

/// Serves `/<user>.keys` for one user over plain HTTP; returns the base URL.
fn keys_server(user: &'static str, body: &'static str) -> String {
    let l = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", l.local_addr().unwrap());
    std::thread::spawn(move || {
        for s in l.incoming() {
            let Ok(mut s) = s else { continue };
            let mut buf = [0u8; 4096];
            let n = s.read(&mut buf).unwrap_or(0);
            let req = String::from_utf8_lossy(&buf[..n]).to_string();
            let found = req.starts_with(&format!("GET /{user}.keys "));
            let (status, body) = if found {
                ("200 OK", body)
            } else {
                ("404 Not Found", "")
            };
            let _ = write!(
                s,
                "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
        }
    });
    base
}

fn record_keys(d: &Daemon, host: &str) -> Vec<String> {
    let state: serde_json::Value =
        serde_json::from_str(&read(&d.path().join("state/state.json"))).unwrap();
    serde_json::from_value(state["nodes"][host]["ssh_keys"].clone()).unwrap()
}

#[test]
fn github_keys_and_ephemeral_count_vms() {
    let base = keys_server("alice", "ssh-ed25519 AAAA1\nssh-ed25519 CFG\n");
    let d = Daemon::start_with(
        "      count: 1\n      persistent: false\n",
        "  github_user: nobody\n  ssh_keys: [\"ssh-ed25519 CFG me@host\"]\n",
        &[("DICER_GITHUB_URL", &base)],
    );
    // The count VM honours `persistent: false`; the unknown github_user
    // is skipped.
    let vm = &d.json(&["vm", "list", "--json"])[0];
    assert_eq!(vm["hostname"], "sbox-1");
    assert_eq!(vm["persistent"], serde_json::Value::Null);
    assert_eq!(record_keys(&d, "sbox-1"), vec!["ssh-ed25519 CFG me@host"]);

    let v = d.json(&[
        "vm",
        "add",
        "sbox",
        "--import-user",
        "alice",
        "--ssh-key",
        "ssh-ed25519 AAAA1 dup",
        "--json",
    ]);
    let host = v["hostname"].as_str().unwrap();
    assert_eq!(
        record_keys(&d, host),
        vec!["ssh-ed25519 CFG me@host", "ssh-ed25519 AAAA1 dup",]
    );
    let out = d.cmd(&["vm", "add", "sbox", "--import-user", "a/b"]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("invalid import_user"),
        "{out:?}"
    );
}

#[test]
fn lifecycle_and_unimplemented() {
    let d = Daemon::start();
    let host = d.add("life");
    d.ok(&["vm", "pause", "life"]);
    d.ok(&["vm", "resume", "life"]);
    d.ok(&["vm", "shutdown", "life"]);
    let desc = d.json(&["vm", "describe", "life", "--json"]);
    assert_eq!(desc["status"], "Stopped");
    d.ok(&["relaunch", "life"]);
    d.ok(&["ready", "life", "--timeout", "30s"]);
    assert_eq!(
        d.ok(&["vm", "exec", &host, "--shell", "", "echo", "back"]),
        "back\n"
    );
    let groups = d.json(&["vm", "group", "--json"]);
    assert_eq!(groups[0]["name"], "sbox");
    let route_cfg: PathBuf = d.path().join("route.yaml");
    std::fs::write(
        &route_cfg,
        "config:\n  host_groups:\n    - name: a\n      network:\n        gateway: 192.168.137.1/24\n",
    )
    .unwrap();
    let route = d.ok(&[
        "vm",
        "route",
        path_str(&route_cfg),
        "--os",
        "linux",
        "--host-ip",
        "10.0.0.5",
    ]);
    assert_eq!(route, "sudo ip route add 192.168.137.0/24 via 10.0.0.5\n");

    let out = d.cmd(&["workspace", "up"]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("not implemented"));
}

/// A sandbox for `dicer wt` tests: a fake host home, a git config with an
/// identity and no signing, and a guest root for pushed worktrees (the
/// `local` runtime shares the host's filesystem).
struct WtEnv {
    home: PathBuf,
    guest: PathBuf,
    gitconfig: PathBuf,
}

impl WtEnv {
    fn new(d: &Daemon) -> Self {
        let home = d.path().join("home");
        let guest = d.path().join("guest");
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&guest).unwrap();
        let gitconfig = d.path().join("gitconfig");
        std::fs::write(
            &gitconfig,
            "[user]\n\tname = Host User\n\temail = host@example.com\n[commit]\n\tgpgsign = false\n[init]\n\tdefaultBranch = main\n",
        )
        .unwrap();
        WtEnv {
            home: std::fs::canonicalize(home).unwrap(),
            guest: std::fs::canonicalize(guest).unwrap(),
            gitconfig,
        }
    }

    fn env(&self, c: &mut Command) {
        c.env("HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", &self.gitconfig)
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("DICER_WT_ROOT", &self.guest);
    }

    /// Run `dicer` from `cwd`.
    fn dicer(&self, d: &Daemon, cwd: &Path, args: &[&str]) -> Output {
        let mut c = d.command(args);
        c.current_dir(cwd);
        self.env(&mut c);
        c.output().unwrap()
    }

    fn dicer_ok(&self, d: &Daemon, cwd: &Path, args: &[&str]) -> String {
        let out = self.dicer(d, cwd, args);
        assert!(
            out.status.success(),
            "dicer {args:?} failed: {}\n{}",
            out.status,
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn git(&self, dir: &Path, args: &[&str]) -> String {
        let mut c = Command::new("git");
        c.arg("-C").arg(dir).args(args);
        self.env(&mut c);
        let out = c.output().unwrap();
        assert!(
            out.status.success(),
            "git {args:?} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap().trim().to_string()
    }

    /// A shell command in the VM, in `cwd`, ignoring the real user's git config.
    fn vm_sh(&self, d: &Daemon, vm: &str, cwd: &str, script: &str) -> String {
        d.ok(&[
            "vm",
            "exec",
            vm,
            "--cwd",
            cwd,
            "--env",
            "GIT_CONFIG_GLOBAL=/dev/null",
            "--env",
            "GIT_CONFIG_NOSYSTEM=1",
            "--",
            script,
        ])
    }
}

fn read(p: &Path) -> String {
    std::fs::read_to_string(p).unwrap()
}

#[test]
fn wt_push_and_pull_a_repo() {
    let d = Daemon::start();
    let w = WtEnv::new(&d);
    let host = d.add("wt");
    let repo = w.home.join("src/proj");
    std::fs::create_dir_all(&repo).unwrap();
    w.git(&repo, &["init", "-q"]);
    std::fs::write(repo.join("a.txt"), "one\n").unwrap();
    std::fs::write(repo.join(".gitignore"), "*.log\n").unwrap();
    std::fs::write(repo.join("run.sh"), "#!/bin/sh\n").unwrap();
    std::fs::set_permissions(
        repo.join("run.sh"),
        std::os::unix::fs::PermissionsExt::from_mode(0o755),
    )
    .unwrap();
    w.git(&repo, &["add", "-A"]);
    w.git(&repo, &["commit", "-qm", "first"]);
    w.git(
        &repo,
        &["remote", "add", "origin", "git@github.com:owner/proj.git"],
    );
    // Uncommitted, untracked, ignored and .dicerignore'd files.
    std::fs::write(repo.join("a.txt"), "one\ntwo\n").unwrap();
    std::fs::write(repo.join("new.txt"), "new\n").unwrap();
    std::fs::write(repo.join("debug.log"), "log\n").unwrap();
    std::fs::write(repo.join(".dicerignore"), "secret.env\n").unwrap();
    std::fs::write(repo.join("secret.env"), "TOKEN=x\n").unwrap();
    std::os::unix::fs::symlink("a.txt", repo.join("link")).unwrap();

    let out = w.dicer_ok(&d, &repo, &["wt", "push", "wt", "."]);
    assert!(out.contains("Pushed main"), "{out}");
    let vm_path = w.guest.join("src/proj");
    let vm = path_str(&vm_path);
    assert!(out.contains(vm), "{out}");

    // A self-contained repository with the working tree as on the host.
    assert!(vm_path.join(".git").is_dir());
    assert_eq!(read(&vm_path.join("a.txt")), "one\ntwo\n");
    assert_eq!(read(&vm_path.join("new.txt")), "new\n");
    assert!(!vm_path.join("debug.log").exists());
    assert!(!vm_path.join("secret.env").exists());
    assert_eq!(
        std::fs::read_link(vm_path.join("link")).unwrap(),
        Path::new("a.txt")
    );
    let mode = std::fs::metadata(vm_path.join("run.sh")).unwrap();
    assert_eq!(
        std::os::unix::fs::PermissionsExt::mode(&mode.permissions()) & 0o111,
        0o111
    );
    assert_eq!(
        std::fs::read_dir(vm_path.join(".git/hooks"))
            .unwrap()
            .count(),
        0
    );
    let status = w.vm_sh(&d, "wt", vm, "git status --porcelain");
    assert!(status.contains(" M a.txt"), "{status}");
    assert!(status.contains("?? new.txt"), "{status}");
    assert!(!status.contains("run.sh"), "{status}");
    assert_eq!(
        w.vm_sh(&d, "wt", vm, "git remote get-url origin").trim(),
        "https://github.com/owner/proj.git"
    );
    assert_eq!(
        w.vm_sh(&d, "wt", vm, "git config user.email").trim(),
        "host@example.com"
    );

    // A second push needs --force.
    let again = w.dicer(&d, &repo, &["wt", "push", "wt", "."]);
    assert!(!again.status.success());
    assert!(String::from_utf8_lossy(&again.stderr).contains("--force"));
    w.dicer_ok(&d, &repo, &["wt", "push", "wt", ".", "--force"]);

    // `wt list` marks the VM for the current directory.
    let list = w.dicer_ok(&d, &repo, &["wt", "list"]);
    let line = list.lines().find(|l| l.contains(&host)).unwrap();
    assert!(line.starts_with('*'), "{list}");
    assert!(line.contains("proj") && line.contains("main"), "{list}");
    let list = w.dicer_ok(&d, &repo, &["wt", "list", "--tag", "nope=1"]);
    assert!(!list.contains(&host), "{list}");

    // Work in the VM: commit, then leave uncommitted changes.
    w.vm_sh(
        &d,
        "wt",
        vm,
        "echo three >> a.txt && git add -A && git commit -qm 'from vm' && echo vm > vm.txt && rm new.txt",
    );
    let vm_head = w
        .vm_sh(&d, "wt", vm, "git rev-parse HEAD")
        .trim()
        .to_string();

    // A host edit since the push blocks the pull.
    std::fs::write(repo.join("a.txt"), "edited on host\n").unwrap();
    let out = w.dicer(&d, &repo, &["wt", "pull", "wt", "."]);
    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("changed since it was pushed"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    std::fs::write(repo.join("a.txt"), "one\ntwo\n").unwrap();

    let out = w.dicer_ok(&d, &repo, &["wt", "pull", "wt", ".", "-v"]);
    assert!(out.contains("Fast-forwarded main"), "{out}");
    assert!(out.contains("from vm"), "{out}");
    assert_eq!(w.git(&repo, &["rev-parse", "HEAD"]), vm_head);
    assert_eq!(
        w.git(&repo, &["rev-parse", &format!("refs/dicer/{host}/main")]),
        vm_head
    );
    assert_eq!(read(&repo.join("a.txt")), "one\ntwo\nthree\n");
    assert_eq!(read(&repo.join("vm.txt")), "vm\n");
    assert!(!repo.join("new.txt").exists());
    assert!(repo.join("debug.log").exists());
    assert!(repo.join("secret.env").exists());
    let host_status = w.git(&repo, &["status", "--porcelain"]);
    assert!(host_status.contains("D new.txt"), "{host_status}");
    assert!(host_status.contains("?? vm.txt"), "{host_status}");

    // Nothing new: the pull is a no-op, even though the tree is dirty.
    let out = w.dicer_ok(&d, &repo, &["wt", "pull", "wt", "."]);
    assert!(out.contains("No new commits"), "{out}");
    assert!(out.contains("0 updated, 0 removed"), "{out}");

    // --launch creates a VM, tagged, and pushes into it.
    let mut c = d.command(&["wt", "push", "--launch", "--rm", "--tag", "role=wt", "."]);
    c.current_dir(&repo);
    w.env(&mut c);
    let other_root = d.path().join("guest2");
    c.env("DICER_WT_ROOT", &other_root);
    let out = c.output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let out = String::from_utf8(out.stdout).unwrap();
    assert!(out.contains("Launched VM sbox-"), "{out}");
    assert!(other_root.join("src/proj/.git").is_dir());
    let list = w.dicer_ok(&d, &repo, &["wt", "list", "--tag", "role=wt"]);
    assert_eq!(list.lines().count(), 3, "{list}");
}

#[test]
fn wt_linked_worktree_no_files_and_divergence() {
    let d = Daemon::start();
    let w = WtEnv::new(&d);
    let host = d.add("lw");
    let main = w.home.join("src/repo");
    std::fs::create_dir_all(&main).unwrap();
    w.git(&main, &["init", "-q"]);
    for i in 1..=3 {
        std::fs::write(main.join("m.txt"), format!("{i}\n")).unwrap();
        w.git(&main, &["add", "-A"]);
        w.git(&main, &["commit", "-qm", &format!("c{i}")]);
    }
    let feat = w.home.join("src/repo-feat");
    w.git(
        &main,
        &["worktree", "add", "-q", "-b", "feat", path_str(&feat)],
    );
    assert!(feat.join(".git").is_file());
    std::fs::write(feat.join("m.txt"), "dirty\n").unwrap();

    w.dicer_ok(
        &d,
        &feat,
        &["wt", "push", "lw", path_str(&feat), "--depth", "1"],
    );
    let vm_path = w.guest.join("src/repo-feat");
    let vm = path_str(&vm_path);
    assert!(vm_path.join(".git").is_dir());
    assert_eq!(
        w.vm_sh(&d, "lw", vm, "git rev-parse --is-shallow-repository")
            .trim(),
        "true"
    );
    assert_eq!(
        w.vm_sh(&d, "lw", vm, "git rev-list --count HEAD").trim(),
        "1"
    );
    assert_eq!(
        w.vm_sh(&d, "lw", vm, "git branch --show-current").trim(),
        "feat"
    );
    assert!(
        w.vm_sh(&d, "lw", vm, "git status --porcelain")
            .contains(" M m.txt")
    );

    // --no-files: commits come back, the VM's uncommitted files do not.
    w.vm_sh(
        &d,
        "lw",
        vm,
        "echo c > c.txt && git add c.txt && git commit -qm 'vm c' && echo x > only-vm.txt",
    );
    // The VM is found from the worktree path alone.
    let out = w.dicer_ok(&d, &feat, &["wt", "pull", "--no-files", path_str(&feat)]);
    assert!(out.contains("Fast-forwarded feat"), "{out}");
    assert_eq!(read(&feat.join("c.txt")), "c\n");
    assert_eq!(read(&feat.join("m.txt")), "dirty\n");
    assert!(!feat.join("only-vm.txt").exists());
    assert_eq!(w.git(&feat, &["log", "-1", "--format=%s"]), "vm c");

    // Both sides commit: no fast-forward.
    w.git(&feat, &["commit", "-qam", "host side"]);
    let host_head = w.git(&feat, &["rev-parse", "HEAD"]);
    w.vm_sh(
        &d,
        "lw",
        vm,
        "echo d > d.txt && git add d.txt && git commit -qm 'vm d'",
    );
    let vm_head = w
        .vm_sh(&d, "lw", vm, "git rev-parse HEAD")
        .trim()
        .to_string();
    let out = w.dicer(&d, &feat, &["wt", "pull", "lw", "."]);
    assert!(!out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("fast-forwarded"));

    // --no-merge imports the commits only.
    w.dicer_ok(&d, &feat, &["wt", "pull", "lw", ".", "--no-merge"]);
    assert_eq!(w.git(&feat, &["rev-parse", "HEAD"]), host_head);
    assert_eq!(
        w.git(&feat, &["rev-parse", &format!("refs/dicer/{host}/feat")]),
        vm_head
    );

    // --force resets to the VM's branch and keeps the old head.
    let out = w.dicer_ok(&d, &feat, &["wt", "pull", "lw", ".", "--force"]);
    assert!(out.contains("Reset feat"), "{out}");
    assert_eq!(w.git(&feat, &["rev-parse", "HEAD"]), vm_head);
    assert_eq!(
        w.git(
            &feat,
            &["rev-parse", &format!("refs/dicer/{host}/previous-head")]
        ),
        host_head
    );
    assert_eq!(read(&feat.join("only-vm.txt")), "x\n");
    assert_eq!(read(&feat.join("d.txt")), "d\n");
    // The main worktree is untouched.
    assert_eq!(w.git(&main, &["branch", "--show-current"]), "main");
    assert_eq!(read(&main.join("m.txt")), "3\n");
}
