//! `dicer-agent proxy`: the guest side of the DicerVM egress proxy.
//!
//! `proxy install` sets up the transparent helper, a systemd service
//! (`dicer-proxy-helper.service`, running `dicer-agent proxy serve`) that:
//!
//! * receives the guest's outbound TCP through nat OUTPUT `REDIRECT` rules
//!   ([`rules`]), finds the original destination (`SO_ORIGINAL_DST`) and the
//!   hostname (TLS SNI or HTTP `Host`, [`sni`]), and carries the connection
//!   through the proxy's TLS port with `CONNECT host:port` ([`upstream`]);
//! * answers DNS on 127.0.0.1:53 by forwarding queries over DNS-over-HTTPS
//!   through the proxy ([`dns`]);
//! * serves the configured TCP tunnels and, on a Unix socket, `proxy connect`
//!   for unprivileged users.
//!
//! It also writes proxy settings for programs that honour them
//! (`/etc/environment`, apt, Docker) and points the resolver at the stub
//! ([`system`]). `proxy uninstall` reverses all of it.

pub mod config;
pub mod dns;
pub mod rules;
pub mod sni;
pub mod system;
pub mod upstream;

use anyhow::{Context, bail};
use clap::{ArgAction, Subcommand};
use std::collections::HashMap;
use std::net::{IpAddr, SocketAddr};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream, UnixListener, UnixStream};
use tokio::task::JoinHandle;

use config::{ProxyConfig, Tunnel, join_host_port, split_host_port};
use sni::{MAX_SNIFF, Sniff};
use system::SystemPaths;
use upstream::{Upstream, splice};

/// How long to wait for a client's first bytes before giving up on finding
/// a hostname (protocols where the server speaks first send nothing).
pub const SNIFF_TIMEOUT: Duration = Duration::from_millis(500);

#[derive(Subcommand, Debug)]
pub enum ProxyCmd {
    /// Install the transparent proxy helper and start it. Needs root.
    Install {
        /// The proxy's IP address. Default: the host of $HTTPS_PROXY or
        /// $HTTP_PROXY.
        ip: Option<IpAddr>,
        /// The proxy client token. Default: from $HTTPS_PROXY or $HTTP_PROXY.
        #[arg(long)]
        token: Option<String>,
        /// Run the local DNS stub (DNS over HTTPS through the proxy) and
        /// point the resolver at it. On by default; `--dns=false` to skip.
        #[arg(long, action = ArgAction::Set, num_args = 0..=1, default_missing_value = "true",
              default_value_t = true)]
        dns: bool,
        /// The proxy's TLS port.
        #[arg(long, default_value_t = config::DEFAULT_HTTPS_PORT)]
        https_port: u16,
        /// The proxy's plain HTTP port (written to HTTP(S)_PROXY, apt and Docker).
        #[arg(long, default_value_t = config::DEFAULT_HTTP_PORT)]
        http_port: u16,
    },
    /// Stop and remove the helper and undo every change `install` made. Needs root.
    Uninstall,
    /// Show the helper's configuration and state.
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Run the helper (what the systemd unit starts). Needs root.
    #[command(hide = true)]
    Serve,
    /// Connect stdin/stdout to HOST:PORT through the proxy, e.g. as an ssh
    /// ProxyCommand: `ssh -o ProxyCommand='dicer-agent proxy connect %h:%p' host`.
    Connect {
        /// HOST:PORT.
        target: String,
    },
    /// Local TCP ports forwarded through the proxy.
    Tunnel {
        #[command(subcommand)]
        cmd: TunnelCmd,
    },
}

#[derive(Subcommand, Debug)]
pub enum TunnelCmd {
    /// Add (or replace) a tunnel: connections to --listen go to DEST. Needs root.
    Add {
        name: String,
        /// Local address to listen on, e.g. 127.0.0.1:5432.
        #[arg(long)]
        listen: SocketAddr,
        /// HOST:PORT to reach through the proxy.
        dest: String,
    },
    /// List the tunnels.
    #[command(visible_alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
    },
    /// Remove a tunnel. Needs root.
    #[command(visible_alias = "rm")]
    Remove { name: String },
}

/// The config path: `$DICER_PROXY_CONFIG` or [`config::CONFIG_PATH`].
pub fn config_path() -> PathBuf {
    std::env::var_os("DICER_PROXY_CONFIG")
        .map(PathBuf::from)
        .unwrap_or_else(|| config::CONFIG_PATH.into())
}

/// Whether the helper owns `/etc/resolv.conf`, so boot setup must leave it
/// alone.
pub fn manages_resolv_conf() -> bool {
    ProxyConfig::load(Path::new(config::CONFIG_PATH))
        .is_ok_and(|c| c.dns && c.restore.resolv_conf.is_some())
}

fn require_root() -> anyhow::Result<()> {
    if !nix::unistd::Uid::effective().is_root() {
        bail!("this command needs root (try sudo)");
    }
    Ok(())
}

pub fn run(cmd: ProxyCmd) -> anyhow::Result<()> {
    let path = config_path();
    match cmd {
        ProxyCmd::Install {
            ip,
            token,
            dns,
            https_port,
            http_port,
        } => install(&path, ip, token, dns, https_port, http_port),
        ProxyCmd::Uninstall => uninstall(&path),
        ProxyCmd::Status { json } => status(&path, json),
        ProxyCmd::Serve => {
            require_root()?;
            crate::init_tracing();
            tokio::runtime::Runtime::new()?.block_on(serve(&path))
        }
        ProxyCmd::Connect { target } => {
            let rt = tokio::runtime::Runtime::new()?;
            let r = rt.block_on(connect_stdio(&path, &target));
            if let Err(e) = r {
                eprintln!("dicer-agent proxy connect: {e:#}");
                std::process::exit(1);
            }
            // Stdin is read on a blocking thread that would hold up a
            // runtime shutdown.
            std::process::exit(0);
        }
        ProxyCmd::Tunnel { cmd } => tunnel(&path, cmd),
    }
}

// ------------------------------------------------------------ install

fn env_proxy() -> Option<config::ProxyUrl> {
    ["HTTPS_PROXY", "https_proxy", "HTTP_PROXY", "http_proxy"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .find(|v| !v.trim().is_empty())
        .and_then(|v| config::parse_proxy_url(&v).ok())
}

fn install(
    path: &Path,
    ip: Option<IpAddr>,
    token: Option<String>,
    dns: bool,
    mut https_port: u16,
    mut http_port: u16,
) -> anyhow::Result<()> {
    require_root()?;
    let from_env = env_proxy();
    let ip = ip
        .or(from_env.as_ref().map(|u| u.ip))
        .context("no proxy IP: pass it as an argument or set HTTPS_PROXY")?;
    let token = token
        .or(from_env.as_ref().and_then(|u| u.token.clone()))
        .context("no token: pass --token or set HTTPS_PROXY=https://proxy:TOKEN@IP:PORT")?;
    if let Some(u) = &from_env
        && u.ip == ip
        && let Some(port) = u.port
    {
        if u.https && https_port == config::DEFAULT_HTTPS_PORT {
            https_port = port;
        } else if !u.https && http_port == config::DEFAULT_HTTP_PORT {
            http_port = port;
        }
    }
    if token.is_empty() || token.contains(['\r', '\n', '"', '@', ' ']) {
        bail!("invalid token");
    }
    if std::process::Command::new("iptables")
        .arg("--version")
        .output()
        .is_err()
    {
        bail!("iptables is not installed (apt-get install iptables)");
    }

    // Keep the tunnels, and what to restore, from an earlier install.
    let prev = ProxyConfig::load(path).ok();
    let mut cfg = ProxyConfig {
        proxy_ip: ip,
        token,
        http_port,
        https_port,
        dns,
        ..prev.clone().unwrap_or_default()
    };
    Upstream::from_config(&cfg).context("load the trust store")?;
    cfg.save(path)?;

    let p = SystemPaths::default();
    system::apply_environment(&p, &cfg)?;
    system::apply_apt(&p, &cfg)?;
    let mut restore = cfg.restore.clone();
    let docker = system::apply_docker(&p, &cfg, &mut restore);
    cfg.restore = restore.clone();
    cfg.save(path)?;
    let docker = docker?;
    if dns {
        let r = system::apply_resolver(&p, &mut restore);
        cfg.restore = restore;
        cfg.save(path)?;
        r?;
    } else {
        system::remove_resolver(&p, &cfg.restore)?;
        cfg.restore.resolv_conf = None;
        cfg.restore.resolved_dropin = false;
        cfg.save(path)?;
    }

    let exe = std::env::current_exe().context("find own executable")?;
    let unit = system::unit_file(&exe);
    let unit_path = p.unit();
    if std::fs::read_to_string(&unit_path).ok().as_deref() != Some(unit.as_str()) {
        crate::boot::write_atomic(&unit_path, unit.as_bytes(), 0o644, None)?;
        system::systemctl(&["daemon-reload"])?;
    }
    system::systemctl(&["enable", system::UNIT_NAME])?;
    // Type=notify: returns once the helper is listening.
    system::systemctl(&["restart", system::UNIT_NAME])?;

    println!(
        "Proxy helper installed: TCP egress goes through {}{}.",
        cfg.https_addr(),
        if dns { ", DNS through DoH" } else { "" }
    );
    if docker
        && std::process::Command::new("systemctl")
            .args(["is-active", "--quiet", "docker.service"])
            .status()
            .is_ok_and(|s| s.success())
    {
        println!("Restart Docker (systemctl restart docker) to apply its proxy settings.");
    }
    Ok(())
}

fn uninstall(path: &Path) -> anyhow::Result<()> {
    require_root()?;
    let cfg = ProxyConfig::load(path).ok();
    let p = SystemPaths::default();
    let _ = system::systemctl(&["disable", "--now", system::UNIT_NAME]);
    if p.unit().exists() {
        std::fs::remove_file(p.unit())?;
        let _ = system::systemctl(&["daemon-reload"]);
    }
    rules::remove()?;
    system::remove_environment(&p)?;
    system::remove_apt(&p)?;
    if let Some(cfg) = &cfg {
        system::remove_docker(&p, &cfg.restore)?;
        system::remove_resolver(&p, &cfg.restore)?;
        let _ = std::fs::remove_file(&cfg.control_socket);
    }
    match std::fs::remove_file(path) {
        Ok(()) => {}
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
        Err(e) => return Err(e).with_context(|| format!("remove {}", path.display())),
    }
    println!("Proxy helper removed.");
    Ok(())
}

fn status(path: &Path, json: bool) -> anyhow::Result<()> {
    let active = system::unit_active();
    let cfg = match ProxyConfig::load(path) {
        Ok(c) => Some(c),
        Err(e) => {
            let denied = e
                .chain()
                .filter_map(|c| c.downcast_ref::<std::io::Error>())
                .any(|e| e.kind() == std::io::ErrorKind::PermissionDenied);
            if denied {
                bail!("cannot read {} (try sudo)", path.display());
            }
            None
        }
    };
    if json {
        let v = match &cfg {
            Some(c) => serde_json::json!({
                "installed": true,
                "active": active,
                "proxy": c.https_addr().to_string(),
                "http_port": c.http_port,
                "https_port": c.https_port,
                "dns": c.dns,
                "tunnels": c.tunnels,
            }),
            None => serde_json::json!({"installed": false, "active": active}),
        };
        println!("{}", serde_json::to_string_pretty(&v)?);
        return Ok(());
    }
    let Some(c) = cfg else {
        println!("Proxy helper: not installed");
        return Ok(());
    };
    println!(
        "Proxy helper: {}",
        if active { "running" } else { "not running" }
    );
    println!(
        "Proxy:        {} (HTTP port {})",
        c.https_addr(),
        c.http_port
    );
    println!(
        "DNS:          {}",
        if c.dns {
            format!("{} -> {}", c.dns_listen, c.doh_url)
        } else {
            "not managed".into()
        }
    );
    println!("Tunnels:      {}", c.tunnels.len());
    for t in &c.tunnels {
        println!("  {:<16} {} -> {}", t.name, t.listen, t.dest);
    }
    Ok(())
}

fn tunnel(path: &Path, cmd: TunnelCmd) -> anyhow::Result<()> {
    match cmd {
        TunnelCmd::Add { name, listen, dest } => {
            require_root()?;
            let mut cfg = ProxyConfig::load(path)?;
            cfg.add_tunnel(Tunnel {
                name: name.clone(),
                listen,
                dest: dest.clone(),
            })?;
            cfg.save(path)?;
            reload_helper()?;
            println!("Tunnel {name}: {listen} -> {dest}");
        }
        TunnelCmd::Remove { name } => {
            require_root()?;
            let mut cfg = ProxyConfig::load(path)?;
            let t = cfg.remove_tunnel(&name)?;
            cfg.save(path)?;
            reload_helper()?;
            println!("Removed tunnel {} ({} -> {})", t.name, t.listen, t.dest);
        }
        TunnelCmd::List { json } => {
            let cfg = ProxyConfig::load(path)?;
            if json {
                println!("{}", serde_json::to_string_pretty(&cfg.tunnels)?);
            } else if cfg.tunnels.is_empty() {
                println!("No tunnels.");
            } else {
                println!("{:<16} {:<22} DEST", "NAME", "LISTEN");
                for t in &cfg.tunnels {
                    println!("{:<16} {:<22} {}", t.name, t.listen.to_string(), t.dest);
                }
            }
        }
    }
    Ok(())
}

fn reload_helper() -> anyhow::Result<()> {
    if system::unit_active() {
        system::systemctl(&["reload", system::UNIT_NAME])?;
    }
    Ok(())
}

// ------------------------------------------------------------ connect

async fn connect_stdio(path: &Path, target: &str) -> anyhow::Result<()> {
    let (host, port) = split_host_port(target)?;
    let target = join_host_port(&host, port);
    let mut stdio = tokio::io::join(tokio::io::stdin(), tokio::io::stdout());
    match ProxyConfig::load(path) {
        Ok(cfg) => {
            let up = Upstream::from_config(&cfg)?;
            let mut s = up.connect(&target).await?;
            splice(&mut stdio, &mut s).await;
        }
        Err(e) => {
            // Unprivileged: ask the helper over its socket.
            let sock = Path::new(config::DEFAULT_CONTROL_SOCKET);
            if !sock.exists() {
                return Err(e);
            }
            let mut s = control_connect(sock, &target).await?;
            splice(&mut stdio, &mut s).await;
        }
    }
    Ok(())
}

/// Asks the helper listening on `sock` for a tunnel to `target`.
pub async fn control_connect(sock: &Path, target: &str) -> anyhow::Result<UnixStream> {
    let mut s = UnixStream::connect(sock)
        .await
        .with_context(|| format!("connect to {}", sock.display()))?;
    s.write_all(format!("{target}\n").as_bytes()).await?;
    let line = read_line(&mut s).await?;
    if line != "OK" {
        bail!("{}", line.strip_prefix("ERR ").unwrap_or(&line));
    }
    Ok(s)
}

async fn read_line<S: tokio::io::AsyncRead + Unpin>(s: &mut S) -> anyhow::Result<String> {
    let mut line = Vec::new();
    loop {
        let b = s.read_u8().await.context("connection closed")?;
        if b == b'\n' {
            break;
        }
        if line.len() > 512 {
            bail!("line too long");
        }
        line.push(b);
    }
    Ok(String::from_utf8_lossy(&line)
        .trim_end_matches('\r')
        .to_string())
}

// ------------------------------------------------------------ serve

/// Reads the first bytes of `client` (up to [`SNIFF_TIMEOUT`]) and returns
/// them with the hostname they name, if any.
pub async fn sniff_client(client: &mut TcpStream) -> (Vec<u8>, Option<String>) {
    let mut buf = Vec::with_capacity(2048);
    let deadline = tokio::time::Instant::now() + SNIFF_TIMEOUT;
    let mut chunk = vec![0u8; 4096];
    loop {
        match sni::sniff(&buf) {
            Sniff::Host(h) => return (buf, Some(h)),
            Sniff::NoHost => return (buf, None),
            Sniff::NeedMore if buf.len() >= MAX_SNIFF => return (buf, None),
            Sniff::NeedMore => {}
        }
        match tokio::time::timeout_at(deadline, client.read(&mut chunk)).await {
            Ok(Ok(n)) if n > 0 => buf.extend_from_slice(&chunk[..n]),
            _ => return (buf, None),
        }
    }
}

/// Carries one redirected connection, originally to `orig`, through the
/// proxy.
pub async fn handle_transparent(mut client: TcpStream, orig: SocketAddr, up: &Upstream) {
    let (head, host) = sniff_client(&mut client).await;
    let host = host.unwrap_or_else(|| orig.ip().to_string());
    let target = join_host_port(&host, orig.port());
    let mut s = match up.connect(&target).await {
        Ok(s) => s,
        Err(e) => {
            tracing::warn!("proxy: {e:#}");
            return;
        }
    };
    tracing::debug!("proxy: {orig} -> CONNECT {target}");
    if !head.is_empty() && s.write_all(&head).await.is_err() {
        return;
    }
    splice(&mut client, &mut s).await;
}

fn original_dst(s: &TcpStream) -> Option<SocketAddr> {
    use nix::sys::socket::{getsockopt, sockopt};
    let a = getsockopt(s, sockopt::OriginalDst).ok()?;
    let ip = std::net::Ipv4Addr::from(u32::from_be(a.sin_addr.s_addr));
    Some(SocketAddr::new(ip.into(), u16::from_be(a.sin_port)))
}

async fn serve_transparent(listener: TcpListener, up: Arc<Upstream>) {
    let me = listener.local_addr().ok();
    loop {
        let (s, peer) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("proxy: accept: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let Some(orig) = original_dst(&s) else {
            tracing::debug!("proxy: {peer}: no original destination");
            continue;
        };
        if Some(orig) == me {
            continue; // a direct connection, not a redirected one
        }
        let _ = s.set_nodelay(true);
        let up = up.clone();
        tokio::spawn(async move { handle_transparent(s, orig, &up).await });
    }
}

/// Serves one tunnel: every connection to `listener` goes to `dest`.
pub async fn serve_tunnel(listener: TcpListener, dest: String, up: Arc<Upstream>) {
    loop {
        let (mut s, _) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("proxy: tunnel accept: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let (up, dest) = (up.clone(), dest.clone());
        tokio::spawn(async move {
            match up.connect(&dest).await {
                Ok(mut u) => splice(&mut s, &mut u).await,
                Err(e) => tracing::warn!("proxy: tunnel: {e:#}"),
            }
        });
    }
}

/// Serves `proxy connect` for users who cannot read the config: a client
/// sends `host:port\n` and gets `OK\n` (then the tunnel) or `ERR ...\n`.
pub async fn serve_control(listener: UnixListener, up: Arc<Upstream>) {
    loop {
        let (mut s, _) = match listener.accept().await {
            Ok(v) => v,
            Err(e) => {
                tracing::warn!("proxy: control accept: {e}");
                tokio::time::sleep(Duration::from_millis(50)).await;
                continue;
            }
        };
        let up = up.clone();
        tokio::spawn(async move {
            let target = match read_line(&mut s).await {
                Ok(t) => t,
                Err(_) => return,
            };
            let target = match split_host_port(&target) {
                Ok((h, p)) => join_host_port(&h, p),
                Err(e) => {
                    let _ = s.write_all(format!("ERR {e}\n").as_bytes()).await;
                    return;
                }
            };
            match up.connect(&target).await {
                Ok(mut u) => {
                    if s.write_all(b"OK\n").await.is_ok() {
                        splice(&mut s, &mut u).await;
                    }
                }
                Err(e) => {
                    let _ = s.write_all(format!("ERR {e:#}\n").as_bytes()).await;
                }
            }
        });
    }
}

/// The running tunnels, by name.
#[derive(Default)]
pub struct Tunnels {
    running: HashMap<String, (Tunnel, JoinHandle<()>)>,
}

impl Tunnels {
    /// Starts, restarts and stops tunnels so that exactly `want` run.
    pub async fn reconcile(&mut self, want: &[Tunnel], up: &Arc<Upstream>) {
        self.running.retain(|name, (t, h)| {
            let keep = want.iter().any(|w| w == t) && !h.is_finished();
            if !keep {
                tracing::info!("proxy: tunnel {name} stopped");
                h.abort();
            }
            keep
        });
        for t in want {
            if self.running.contains_key(&t.name) {
                continue;
            }
            // A stopped tunnel's port may take a moment to free up.
            let mut bound = None;
            for _ in 0..20 {
                match TcpListener::bind(t.listen).await {
                    Ok(l) => {
                        bound = Some(l);
                        break;
                    }
                    Err(_) => tokio::time::sleep(Duration::from_millis(50)).await,
                }
            }
            let Some(l) = bound else {
                tracing::warn!("proxy: tunnel {}: cannot listen on {}", t.name, t.listen);
                continue;
            };
            tracing::info!("proxy: tunnel {}: {} -> {}", t.name, t.listen, t.dest);
            let h = tokio::spawn(serve_tunnel(l, t.dest.clone(), up.clone()));
            self.running.insert(t.name.clone(), (t.clone(), h));
        }
    }

    pub fn names(&self) -> Vec<String> {
        let mut v: Vec<_> = self.running.keys().cloned().collect();
        v.sort();
        v
    }
}

/// Tells systemd (`Type=notify`) the service is ready.
fn sd_notify_ready() {
    let Some(path) = std::env::var_os("NOTIFY_SOCKET") else {
        return;
    };
    let sock = match std::os::unix::net::UnixDatagram::unbound() {
        Ok(s) => s,
        Err(_) => return,
    };
    let bytes = std::os::unix::ffi::OsStrExt::as_bytes(path.as_os_str());
    let r = if let Some(name) = bytes.strip_prefix(b"@") {
        use std::os::linux::net::SocketAddrExt;
        std::os::unix::net::SocketAddr::from_abstract_name(name)
            .and_then(|a| sock.send_to_addr(b"READY=1", &a))
    } else {
        sock.send_to(b"READY=1", Path::new(&path))
    };
    if let Err(e) = r {
        tracing::warn!("proxy: sd_notify: {e}");
    }
}

/// The helper: binds everything, applies the firewall rules, then serves
/// until SIGTERM. SIGHUP reloads the tunnels and the rules.
pub async fn serve(path: &Path) -> anyhow::Result<()> {
    let cfg = ProxyConfig::load(path)?;
    let up = Arc::new(Upstream::from_config(&cfg)?);
    let p = SystemPaths::default();

    let transparent = TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], cfg.redirect_port)))
        .await
        .with_context(|| format!("listen on 127.0.0.1:{}", cfg.redirect_port))?;
    tokio::spawn(serve_transparent(transparent, up.clone()));

    if cfg.dns {
        // Boot setup or the image may have rewritten it since install.
        if cfg.restore.resolv_conf.is_some()
            && let Err(e) = system::ensure_resolv_conf(&p)
        {
            tracing::warn!("proxy: resolv.conf: {e:#}");
        }
        let url = config::parse_doh_url(&cfg.doh_url)?;
        let doh = Arc::new(dns::Doh::new((*up).clone(), url));
        let udp = tokio::net::UdpSocket::bind(cfg.dns_listen)
            .await
            .with_context(|| format!("listen on udp {}", cfg.dns_listen))?;
        let tcp = TcpListener::bind(cfg.dns_listen)
            .await
            .with_context(|| format!("listen on tcp {}", cfg.dns_listen))?;
        tokio::spawn(dns::serve_udp(udp, doh.clone()));
        tokio::spawn(dns::serve_tcp(tcp, doh));
    }

    let _ = std::fs::remove_file(&cfg.control_socket);
    let control = UnixListener::bind(&cfg.control_socket)
        .with_context(|| format!("listen on {}", cfg.control_socket.display()))?;
    std::fs::set_permissions(&cfg.control_socket, std::fs::Permissions::from_mode(0o666))?;
    tokio::spawn(serve_control(control, up.clone()));

    rules::apply(&cfg)?;
    let mut tunnels = Tunnels::default();
    tunnels.reconcile(&cfg.tunnels, &up).await;
    tracing::info!(
        "proxy: helper ready: TCP via {}{}",
        cfg.https_addr(),
        if cfg.dns { ", DNS via DoH" } else { "" }
    );
    sd_notify_ready();

    use tokio::signal::unix::{SignalKind, signal};
    let mut hup = signal(SignalKind::hangup())?;
    let mut term = signal(SignalKind::terminate())?;
    let mut int = signal(SignalKind::interrupt())?;
    loop {
        tokio::select! {
            _ = hup.recv() => {
                match ProxyConfig::load(path) {
                    Ok(new) => {
                        tunnels.reconcile(&new.tunnels, &up).await;
                        if let Err(e) = rules::apply(&new) {
                            tracing::warn!("proxy: rules: {e:#}");
                        }
                        tracing::info!("proxy: reloaded; tunnels: {:?}", tunnels.names());
                    }
                    Err(e) => tracing::warn!("proxy: reload: {e:#}"),
                }
            }
            _ = term.recv() => break,
            _ = int.recv() => break,
        }
    }
    let _ = std::fs::remove_file(&cfg.control_socket);
    Ok(())
}
