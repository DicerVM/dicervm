//! What each launcher installs, copies and allows.

/// How the agent gets into the guest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Install {
    /// Nothing to install (`dicer workspace`).
    None,
    /// `arkade get NAME --path /usr/local/bin`.
    Arkade(&'static str),
    /// Pi's release tarball from GitHub (arkade has no Pi), unpacked to
    /// /usr/local/lib/pi with /usr/local/bin/pi linked to it.
    PiRelease,
}

/// How a credential is obtained on the host for the egress proxy.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Login {
    /// `CODEX_HOME=DIR codex login`.
    Codex,
    /// `CLAUDE_CONFIG_DIR=DIR claude auth login`.
    Claude,
    /// GitHub device flow with the Copilot editor client id, as opencode
    /// does; no host tool needed.
    GithubCopilot,
}

/// An allow rule for the agent's proxy client.
#[derive(Debug, Clone, Copy)]
pub struct HostRule {
    pub host: &'static str,
    /// Suffix of the secret injected here: `Some("")` is `dicer-AGENT`,
    /// `Some("-x")` is `dicer-AGENT-x`. None: no secret.
    pub secret: Option<&'static str>,
    pub methods: &'static [&'static str],
    pub paths: &'static [&'static str],
}

const fn host(host: &'static str) -> HostRule {
    HostRule {
        host,
        secret: None,
        methods: &[],
        paths: &[],
    }
}

const fn secret_host(host: &'static str) -> HostRule {
    HostRule {
        host,
        secret: Some(""),
        methods: &[],
        paths: &[],
    }
}

/// The proxy side of an agent: its credential stays on the host and the
/// proxy injects it.
#[derive(Debug, Clone, Copy)]
pub struct ProxySpec {
    /// dicer-proxy secret type.
    pub secret_type: &'static str,
    pub login: Login,
    /// File name of the credential in the login directory.
    pub login_file: &'static str,
    /// The live credential of the agent on the host, relative to $HOME
    /// (`--adopt-host-credentials`).
    pub host_file: &'static str,
    /// Allow rules, in match order.
    pub rules: &'static [HostRule],
    /// Session environment.
    pub env: &'static [(&'static str, &'static str)],
}

#[derive(Debug, Clone, Copy)]
pub struct Spec {
    pub name: &'static str,
    pub title: &'static str,
    /// Command started in the workspace; None starts a login shell.
    pub command: Option<&'static str>,
    pub install: Install,
    /// Files and directories under $HOME copied by `--copy-credentials`.
    pub copy: &'static [&'static str],
    pub proxy: Option<ProxySpec>,
}

/// DNS of the guest helper (DNS over HTTPS through the proxy).
pub const DOH: HostRule = HostRule {
    host: "cloudflare-dns.com",
    secret: None,
    methods: &["POST"],
    paths: &["/dns-query"],
};

/// Hosts the install steps download from. They get passthrough rules that
/// expire after [`INSTALL_TTL_SECS`].
pub const INSTALL_HOSTS: &[&str] = &[
    "get.arkade.dev",
    "github.com",
    "api.github.com",
    "raw.githubusercontent.com",
    "objects.githubusercontent.com",
    "release-assets.githubusercontent.com",
    "storage.googleapis.com",
    "archive.ubuntu.com",
    "security.ubuntu.com",
];

pub const INSTALL_TTL_SECS: u64 = 30 * 60;

pub const AMP: Spec = Spec {
    name: "amp",
    title: "Amp",
    command: Some("amp --dangerously-allow-all"),
    install: Install::Arkade("amp"),
    copy: &[".local/share/amp/secrets.json", ".config/amp/settings.json"],
    proxy: None,
};

pub const CLAUDE: Spec = Spec {
    name: "claude",
    title: "Claude Code",
    command: Some("claude --dangerously-skip-permissions"),
    install: Install::Arkade("claude"),
    copy: &[
        ".claude/.credentials.json",
        ".claude/settings.json",
        ".claude.json",
    ],
    proxy: Some(ProxySpec {
        secret_type: "oauth-claude",
        login: Login::Claude,
        login_file: ".credentials.json",
        host_file: ".claude/.credentials.json",
        rules: &[secret_host("api.anthropic.com")],
        env: &[
            ("DISABLE_AUTOUPDATER", "1"),
            ("CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC", "1"),
        ],
    }),
};

pub const CODEX: Spec = Spec {
    name: "codex",
    title: "Codex",
    command: Some("codex --dangerously-bypass-approvals-and-sandbox"),
    install: Install::Arkade("codex"),
    copy: &[".codex/auth.json", ".codex/config.toml"],
    proxy: Some(ProxySpec {
        secret_type: "oauth-codex",
        login: Login::Codex,
        login_file: "auth.json",
        host_file: ".codex/auth.json",
        rules: &[secret_host("chatgpt.com")],
        env: &[],
    }),
};

/// The GitHub API calls Copilot clients make with the user's token. The
/// token exchange (`/copilot_internal/v2/token`) is left out: it would hand
/// a session token to the guest.
const GITHUB_COPILOT_USER: HostRule = HostRule {
    host: "api.github.com",
    secret: Some("-github"),
    methods: &["GET"],
    paths: &["/copilot_internal/user", "/user"],
};

pub const COPILOT: Spec = Spec {
    name: "copilot",
    title: "GitHub Copilot CLI",
    command: Some("copilot --allow-all-tools"),
    install: Install::Arkade("copilot"),
    copy: &[".config/github-copilot/apps.json", ".copilot/config.json"],
    proxy: Some(ProxySpec {
        secret_type: "oauth-github-copilot",
        login: Login::GithubCopilot,
        login_file: "auth.json",
        host_file: ".local/share/opencode/auth.json",
        rules: &[
            secret_host("api.githubcopilot.com"),
            HostRule {
                host: "api.individual.githubcopilot.com",
                secret: Some("-individual"),
                methods: &[],
                paths: &[],
            },
            GITHUB_COPILOT_USER,
        ],
        env: &[("COPILOT_GITHUB_TOKEN", super::placeholder::GITHUB_TOKEN)],
    }),
};

pub const OPENCODE: Spec = Spec {
    name: "opencode",
    title: "OpenCode",
    command: Some("opencode"),
    install: Install::Arkade("opencode"),
    copy: &[
        ".local/share/opencode/auth.json",
        ".config/opencode/opencode.json",
    ],
    proxy: Some(ProxySpec {
        secret_type: "oauth-github-copilot",
        login: Login::GithubCopilot,
        login_file: "auth.json",
        host_file: ".local/share/opencode/auth.json",
        rules: &[
            secret_host("api.githubcopilot.com"),
            host("models.opencode.ai"),
            host("models.dev"),
        ],
        env: &[],
    }),
};

pub const PI: Spec = Spec {
    name: "pi",
    title: "Pi",
    command: Some("pi"),
    install: Install::PiRelease,
    copy: &[".pi/agent"],
    proxy: None,
};

pub const WORKSPACE: Spec = Spec {
    name: "workspace",
    title: "workspace",
    command: None,
    install: Install::None,
    copy: &[],
    proxy: None,
};

/// Session environment when the egress proxy is used: Node.js does not
/// read the system trust store, so it is given the group CA.
pub const PROXY_ENV: &[(&str, &str)] = &[
    ("NODE_EXTRA_CA_CERTS", "/runner/ca.crt"),
    ("SSL_CERT_FILE", "/etc/ssl/certs/ca-certificates.crt"),
];
