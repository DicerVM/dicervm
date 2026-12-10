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
        let dir = tempfile::tempdir().unwrap();
        let sock = dir.path().join("api.sock");
        let cfg = dir.path().join("dicer.yaml");
        std::fs::write(
            &cfg,
            format!(
                "config:\n  host_groups:\n    - name: sbox\n      count: 0\n      vcpu: 2\n      ram_gb: 2\n  api:\n    socket: {}\n",
                sock.display()
            ),
        )
        .unwrap();
        let p = dir.path();
        let log = std::fs::File::create(p.join("daemon.log")).unwrap();
        let child = Command::new(BIN)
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
