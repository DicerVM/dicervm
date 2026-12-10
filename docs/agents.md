# Coding agents in VMs

`dicer claude`, `dicer codex`, `dicer opencode`, `dicer copilot`, `dicer
amp` and `dicer pi` run a coding agent in a VM of its own. `dicer workspace`
does the same with a plain shell and no agent. They follow SlicerVM's
commands of the same names, with one difference: the agent's credentials
stay on the host (see "Credentials").

## Ways to run

The optional argument picks what happens:

- No argument: create a VM, install the agent and stop. The command prints
  how to attach. Nothing from the current directory is copied.
- A directory, e.g. `dicer codex .`: as above, then copy the directory in
  and start the agent there. The copy lands at the same path relative to
  the guest user's home as it has relative to yours (`~/src/app` becomes
  `/home/ubuntu/src/app`); a directory outside your home goes to
  `~/NAME`. Patterns in `.dicerignore` (or `.slicerignore`) at its root are
  left out; the syntax is that of `.gitignore` without `!` negation.
- `--worktree [PATH]` (`--wt`): push a git worktree with a self-contained
  `.git` instead of copying files, as `dicer wt push` does, and start the
  agent in it. `dicer wt pull VM .` brings its commits back.
- Anything else is taken as an existing VM, by hostname or name: wait for
  it and attach again, e.g. `dicer codex codex-1`.

A launch:

1. picks the host group (the only one, or `--hostgroup`),
2. creates a VM tagged `agent` and the agent's name (`workspace` for
   `dicer workspace`), plus `--name` and `--tag`,
3. waits for the guest agent (`--timeout`, default 5m),
4. for agents using the egress proxy, creates a proxy client for the VM
   and routes the guest's traffic through the proxy,
5. copies your git `user.name`, `user.email` and harmless preferences
   (default branch, pull and push behaviour, colours and the like) into
   `~/.gitconfig`. Credential helpers, url rewrites, includes and signing
   settings are not copied,
6. writes placeholder credentials, or with `--copy-credentials` the real
   files,
7. copies the workspace,
8. installs the agent unless it is already there,
9. writes `~/.dicer/AGENT.sh`, which sets the environment, changes to the
   workspace and starts the agent,
10. attaches, unless no argument was given.

Ctrl-C before the session starts deletes the VM. If a step fails the VM is
kept so it can be inspected, unless `--rm` was given.

Sandboxes are persistent. `--rm` makes the VM non-persistent and deletes it,
with its proxy client, when the session ends.

## Sessions

`--tmux` picks how the session runs:

- `none` (default): the agent runs on a terminal in the guest. Leaving the
  agent ends the session, and so does Ctrl+].
- `remote`: the agent runs in tmux inside the VM (tmux is installed if
  missing), in a tmux session named after the agent. Detach with the tmux
  prefix and `d`; running the command again attaches to the same session.
- `local`: tmux on this host, named `dicer-HOSTNAME`, with the agent on the
  left and a shell in the VM on the right. Both panes run this `dicer`
  binary.

Agents start in their most permissive mode, since the VM is the sandbox:
`claude --dangerously-skip-permissions`, `codex
--dangerously-bypass-approvals-and-sandbox`, `copilot --allow-all-tools` and
`amp --dangerously-allow-all`. Arguments to `~/.dicer/AGENT.sh` run instead
of the agent, in the same environment and directory.

## Installation

Installs run as root in the guest and need its network:

- Claude Code, Codex, OpenCode, Copilot CLI and Amp: arkade, installed
  with its official installer (`curl -fsSL https://get.arkade.dev | sh`),
  then `arkade get NAME --path /usr/local/bin`. All are single binaries
  (Codex comes with its `codex-code-mode-host` helper); none needs Node.js.
- Pi: arkade has no Pi, so the official release tarball
  (`pi-linux-x64.tar.gz` or `pi-linux-arm64.tar.gz` from
  github.com/earendil-works/pi) is unpacked to /usr/local/lib/pi and linked
  as /usr/local/bin/pi.

An agent already on the PATH (for example in a VM forked from a prepared
commit) is not installed again.

## Credentials

Claude Code, Codex, OpenCode and the Copilot CLI have a secret type in the
egress proxy (docs/proxy.md). For them the launcher hands the login to the
proxy, and the VM gets a proxy client of its own and placeholder files
that let the agent believe it is logged in:

- Codex: `~/.codex/auth.json` with the account id and the id token's
  claims (plan, email), but tokens that are not real, and a recent
  `last_refresh` so Codex does not try to refresh it. The proxy sends the
  real token to chatgpt.com.
- Claude Code: `~/.claude/.credentials.json` with placeholder tokens that
  do not expire for years, and `~/.claude.json` marking onboarding done
  with the account details. The proxy sends the real token to
  api.anthropic.com.
- OpenCode: `~/.local/share/opencode/auth.json` with a placeholder GitHub
  Copilot entry. The proxy sends the real token to api.githubcopilot.com;
  models.opencode.ai and models.dev (model lists) are allowed without it.
- Copilot CLI: `COPILOT_GITHUB_TOKEN` set to a placeholder in the session.
  The proxy sends the real token to api.githubcopilot.com,
  api.individual.githubcopilot.com and two GitHub API paths
  (`/copilot_internal/user`, `/user`).

Where the login comes from:

- By default, a login of its own under `~/.config/dicer/logins/AGENT`
  (mode 0700). The first launch runs the agent's own login on the host
  with its configuration pointed there: `CODEX_HOME=DIR codex login` and
  `CLAUDE_CONFIG_DIR=DIR claude auth login`. OpenCode and Copilot use
  GitHub's device flow with the client id of Copilot in editors, which
  needs no tool on the host. The proxy refreshes the token and rotates the
  refresh token, so a login of its own keeps the agent on the host logged
  in. `--login` logs in again.
- `--credentials FILE` adopts a credentials file in the format the proxy
  type takes. Later launches without login flags keep using that file
  while there is no login of its own.
- `--adopt-host-credentials` adopts the agent's own login on the host
  (`~/.codex/auth.json`, `~/.claude/.credentials.json`,
  `~/.local/share/opencode/auth.json`). Once the proxy refreshes it, the
  agent on the host has to log in again.

The login is stored in the proxy as secret `dicer-AGENT` (Copilot has
three, one per host) and stored again only when the file changes, or when
the secret is missing. A SHA-256 of the adopted file is kept next to the
login. Reattaching refreshes the placeholders.

The proxy client is named after the VM's hostname. Its rules allow the
agent's API host with the secret, `POST
https://cloudflare-dns.com/dns-query` for the guest helper's DNS and, for
30 minutes, the download hosts of the install step as passthrough
(get.arkade.dev, github.com, api.github.com, raw.githubusercontent.com,
objects.githubusercontent.com, release-assets.githubusercontent.com,
storage.googleapis.com, archive.ubuntu.com, security.ubuntu.com). Nothing
else is allowed, including the agents' own token refresh endpoints
(auth.openai.com, platform.claude.com), which only ever see placeholders.
Add rules with `dicer proxy allow HOSTNAME --host ...`
for package registries and the like. `dicer vm delete` does not remove the
client; `dicer proxy client delete HOSTNAME` does.

The launcher needs a running proxy for the VM's host group, and the group
needs its CA:

```yaml
config:
  host_groups:
    - name: agents
      count: 0
      ca:
        generate: true
      network:
        mode: isolated
        drop: ["0.0.0.0/0"]
        allow: ["192.168.222.1:3128", "192.168.222.1:3129"]
```

```sh
sudo dicer proxy up --hostgroup agents --bind 192.168.222.1
```

The launcher reads the proxy's address from `GET /proxy/v1/info` and runs
`dicer-agent proxy install` in the guest with the client's token. In bridge
mode the token stays out of the VM just the same, but the VM could bypass
the proxy by removing the helper; isolated mode prevents that. The session
sets `NODE_EXTRA_CA_CERTS=/runner/ca.crt` and
`SSL_CERT_FILE=/etc/ssl/certs/ca-certificates.crt` so the agents trust the
proxy's certificates. For Claude Code it also sets `DISABLE_AUTOUPDATER=1`
and `CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC=1`.

Amp and Pi have no proxy secret type, and `dicer workspace` has no agent.
They get no credentials; log in inside the VM.

`--copy-credentials` copies the agent's files from your home instead, as
SlicerVM does, with their modes, owned by the guest user, and makes the
directory holding them 0700. Missing files are skipped. The proxy is then
not used. The files are:

- Amp: `~/.local/share/amp/secrets.json`, `~/.config/amp/settings.json`
- Claude Code: `~/.claude/.credentials.json`, `~/.claude/settings.json`,
  `~/.claude.json`
- Codex: `~/.codex/auth.json`, `~/.codex/config.toml`
- Copilot CLI: `~/.config/github-copilot/apps.json`,
  `~/.copilot/config.json`
- OpenCode: `~/.local/share/opencode/auth.json`,
  `~/.config/opencode/opencode.json`
- Pi: `~/.pi/agent`

Anything in the VM can read copied credentials, and a VM forked from a
commit of it inherits them.

Inner HTTPS requests through the proxy are HTTP/1.1. WebSocket
connections, which Codex uses for its model API, are passed through with the
secret injected into the handshake.

## Flags

- `--hostgroup NAME` (`-g`)
- `--uid N`: the guest user for copies and sessions (default: the guest's
  non-root user)
- `--timeout D`: wait for the guest agent (default 5m)
- `--tmux none|local|remote`
- `--name NAME` (`-n`), `--tag k=v` (`-t`, repeatable): new VMs only
- `--worktree [PATH]` (`--wt`)
- `--rm`
- `--copy-credentials`, `--login`, `--credentials FILE`,
  `--adopt-host-credentials`
- `--url`, `--token`, `--token-file`: the API, as for every command

## Differences from SlicerVM

- Credentials go to the egress proxy by default; copying them is
  `--copy-credentials`.
- Pi is installed from its release tarball, as arkade has no Pi.
- The agents start in their permissive modes.
- `dicer workspace up|down|push|pull|status` are reserved for declarative
  workspaces and not implemented yet.
