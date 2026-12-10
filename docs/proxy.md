# Egress proxy

The daemon runs an HTTP(S) proxy for each host group with a `proxy:`
block. VMs reach the internet only through it, and only where an allow rule
lets them. It can add credentials to requests so the VM never holds them.
Its admin API follows SlicerVM's `slicer proxy` API; the `proxy:` block is
a DicerVM extension (SlicerVM runs its proxy as a separate command).

It is meant for host groups in isolated network mode whose `drop`/`allow`
lists leave the proxy as the only reachable address. In bridge mode VMs
have NAT to the internet and do not need the proxy.

## Concepts

- A client is a name and a token. A VM sends the token in
  `Proxy-Authorization` (curl does this for
  `HTTPS_PROXY=https://proxy:TOKEN@192.168.222.1:3129`); that is how the
  proxy knows which client it is. Requests without a valid token get 407.
- A secret is a credential for one host (exact, `*.suffix` or `*`).
- An allow rule belongs to a client and names a host, and optionally
  methods, paths, ports, a TTL and a secret, or `passthrough`. A client
  with no rules reaches nothing. Rules are checked in the order they were
  added and the first match wins.

Clients, secrets and rules are shared by every host group's proxy: a
client can use any of them, and a rule change applies to all at once.

## Setup

```yaml
config:
  host_groups:
    - name: sbox
      count: 0
      network:
        mode: isolated
        drop: ["0.0.0.0/0"]
      proxy:
        bind: 192.168.222.1
        deny_cidrs: ["192.168.1.0/24"]
```

Then, as root, `dicer up dicer.yaml`. `dicer new sbox --net isolated
--drop 0.0.0.0/0 --proxy` writes such a config. `proxy: {}` or `proxy:
true` takes every default.

The daemon starts the proxies before it boots any VM and stops them when
it exits. Each one uses its host group's CA (`<state-dir>/ca/G`) to issue
its own certificate and the certificates it presents when it intercepts
HTTPS. A group with `proxy:` always has `ca: {generate: true}`, set
implicitly when missing, so its VMs trust that CA.

When the group's `allow`/`drop` lists restrict traffic (there is an
`allow` list, or `drop` has `0.0.0.0/0`), `<bind>:<http_port>` and
`<bind>:<https_port>` are added to `allow`. Without such lists nothing is
dropped, and the lists are left alone.

Fields of `proxy:`:

- `bind`: an address, or ADDRESS/PREFIX (default 192.168.222.1). Each
  group needs its own. When no interface has the address, the daemon adds
  it to a dummy interface named `dpx` plus the address in hex
  (192.168.222.1 gives `dpxc0a8de01`), as a /32 or with the given prefix,
  and deletes that interface when it stops. An address that another
  interface already has, or a loopback address, is left alone.
- `http_port` (3128) and `https_port` (3129). Both speak the HTTP proxy
  protocol; on the second the client first makes a TLS connection to the
  proxy, whose certificate is issued by the group CA for the bind address
  and every `sans` entry. 0 picks a free port.
- `deny_cidrs`: addresses the proxy never connects to, whatever the rules
  say. The host name is resolved once and the proxy connects only to the
  addresses it checked; if any of them is denied the request is refused.
  When unset, the list is 0.0.0.0/8, 10.0.0.0/8, 100.64.0.0/10,
  127.0.0.0/8, 169.254.0.0/16, 172.16.0.0/12, 192.168.0.0/16, 224.0.0.0/4,
  ::/128, ::1/128, fc00::/7, fe80::/10, ff00::/8 and the subnets of the
  host's own addresses at startup. An explicit list replaces it; `[]`
  denies nothing.
- `mode`: `strict` (default) or `audit`; see below.
- `trace`: log every stage of a connection at info level: connection
  accepted, request received, authenticated, rule matched, egress check
  passed, hijacked connection, wrote CONNECT 200, issued MITM leaf, inner
  TLS handshake ok, entering MITM tunnel.
- `sans`: extra names or addresses for the listener certificate.

The daemon fails to start when a proxy cannot bind its address or ports.


## Using it from a VM

```sh
TOKEN=$(dicer proxy client create web-1)
dicer proxy allow web-1 --host example.com
dicer vm exec --env HTTPS_PROXY="https://proxy:$TOKEN@192.168.222.1:3129" \
  sbox-1 -- curl -sS https://example.com
```

`HTTP_PROXY=http://:TOKEN@192.168.222.1:3128` works for plain http URLs.
Clients that do not use the system trust store need the CA file, for
example `NODE_EXTRA_CA_CERTS=/runner/ca.crt` for Node.js.

## How requests are handled

A CONNECT is checked against the client's rules by host and port (rules
without ports cover 80 and 443). Without a match it gets 403 in strict
mode. With a passthrough rule the proxy connects to the destination and
copies bytes both ways without looking at them, which suits SSH, databases
and clients that pin certificates. Otherwise the proxy answers 200, ends
the client's TLS itself with a certificate for the requested name, and
reads the HTTP/1.1 requests inside. Only HTTP/1.1 is offered in ALPN, so
HTTP/2 clients fall back to it. Each request is checked against the rules
again with its method and path; one that matches no rule gets 403. A
matching request is sent to the destination over TLS verified against the
host's system CAs, with the response streamed back. Connections stay open
for further requests.

WebSocket handshakes (`GET` with `Upgrade: websocket`) are checked and get
the secret injected like any other request. When the destination answers
`101 Switching Protocols`, the proxy connects the two sides and passes the
WebSocket frames through without inspecting them.

Plain `http://` requests in absolute form (what clients send to an HTTP
proxy) go through the same checks.

Paths match exactly, `*` matches any path, and `PREFIX/*` matches anything
under `PREFIX/`. Requests whose path contains `.` or `..` segments
(including percent-encoded ones) are refused. Methods compare without case.
Host patterns match exactly, `*.example.com` matches any subdomain (not
example.com itself) and `*` matches every host.

When the matching rule names a secret, the client's `Authorization` header
is removed and the secret's is set. A rule whose secret is missing, or
whose secret is for a different host, does not match. `Proxy-Authorization`
and other hop-by-hop headers are never forwarded, and `Host` is set to the
destination the client connected to.

Rule changes apply to the next request, also on connections already open.
Expired rules stop matching at once and are removed within ten seconds.

Each decision is logged:

```
allow client=web-1 method=GET scheme=https host=example.com port=443 path=/ status=200
deny client=web-1 method=CONNECT scheme=https host=other.example port=443 mode=strict reason=no-rule
```

## Audit mode

With `--mode audit`, a CONNECT that no rule allows is still answered with
200 and intercepted. The first request inside is logged with its method and
path and answered with 403; nothing is sent upstream. Use this to find out
which paths a workload needs:

```
deny client=web-1 method=GET scheme=https host=api.example.com port=443 path=/v1/models mode=audit reason=no-rule
```

If the client does not trust the CA, only the failed TLS handshake is
logged.

## Secrets

```sh
dicer proxy secret create llm --host api.example.com --value-file ./token
dicer proxy allow web-1 --host api.example.com --secret llm
```

The value comes from `--value` or `--value-file` (trailing whitespace is
stripped). `--force` replaces an existing secret; rules keep pointing at it
by name. Values are never returned by the API. A secret is injected only
into requests for its own host, and only through a rule that names it.

## Secret types

`--type` selects how the value is read and what is injected. `bearer` and
`basic` are fixed values. The other types are adopted: the credential is
obtained on the host (by the tool's own login or by `dicer proxy oauth`),
handed to the proxy, and from then on kept by the proxy. The VM never sees
it.

For adopted types the proxy:

- refreshes the access token in the background five minutes before it
  expires, and on demand if a request finds it due;
- writes rotated material (a new refresh token, a new access token and its
  expiry) back to the sealed state, so a restart continues where it left
  off. The JSON of `secret list` shows when the secret was adopted
  (`adopted_at`) and last refreshed (`refreshed_at`);
- logs each refresh, for example `secret claude: refreshed oauth-claude
  token, valid until 2026-12-10T18:00:00Z`;
- answers a request whose token cannot be refreshed with 502 `credential
  unavailable (secret NAME)` without sending it upstream, logs `deny ...
  reason=secret-error` and a line such as `secret grok: oauth-xai token
  refresh failed: xAI token endpoint returned 400 Bad Request:
  invalid_grant (token revoked)`, and retries in the background with
  backoff. A token that is due but not yet expired is still used while the
  refresh fails.

Log lines and errors carry the HTTP status and the OAuth `error` fields
only; tokens, refresh tokens and client secrets are never logged.

Every adopted type accepts extra fields that override its endpoints, so a
credential can be pointed at a different (or test) server: `token_endpoint`
and `client_id` where the type refreshes through OAuth, `api_endpoint` for
`github-app`.

Re-adopting after a new login on the host is `secret create --force` with
the new file.

### bearer

The value is sent as `Authorization: Bearer VALUE`. This is the default.

### basic

The value is `user:pass` and is sent as `Authorization: Basic
base64(user:pass)`.

### oauth-claude

For Claude Code logged in with a Claude subscription:

```sh
dicer proxy secret create claude-1 --host api.anthropic.com \
  --type oauth-claude --value-file ~/.claude/.credentials.json
```

The value is Claude Code's `.credentials.json`
(`claudeAiOauth.accessToken`, `refreshToken`, `expiresAt` in milliseconds,
`scopes`) or a JSON object with `accessToken` and `refreshToken` at the top
level (snake_case also works). `refreshToken` is required.

Requests get `Authorization: Bearer ACCESS`. A client `x-api-key` header is
removed, and `oauth-2025-04-20` is added to `anthropic-beta` unless the
client already sent it, because the Messages API only accepts OAuth access
tokens with that beta flag. The VM can therefore run Claude Code with a
placeholder API key.

Refresh is a JSON POST of `grant_type=refresh_token`, the refresh token and
Claude Code's client id `9d1c250a-e61b-44d9-88ed-5944d1962f5e` to
`https://platform.claude.com/v1/oauth/token` (the endpoint that replaced
`console.anthropic.com/v1/oauth/token`). Both can be overridden with
`token_endpoint` and `client_id`.

### oauth-codex

For Codex logged in with ChatGPT (`codex login`):

```sh
dicer proxy secret create codex-1 --host chatgpt.com \
  --type oauth-codex --value-file ~/.codex/auth.json
```

The value is Codex's `auth.json` (`tokens.access_token`, `refresh_token`,
`id_token`, `account_id`) or the same fields at the top level.
`refresh_token` is required; `account_id` may be left out when the id token
carries it. The expiry is the access token's `exp` claim, or `expires_at`
when given.

Requests get `Authorization: Bearer ACCESS` and `chatgpt-account-id:
ACCOUNT`. Refresh is a JSON POST of `grant_type=refresh_token`, the refresh
token and Codex's client id `app_EMoamEEZ73f0CkXaXp7hrann` to
`https://auth.openai.com/oauth/token`.

### oauth-github-copilot

For GitHub Copilot through opencode:

```sh
dicer proxy secret create copilot-1 --host api.githubcopilot.com \
  --type oauth-github-copilot --value-file ~/.local/share/opencode/auth.json
```

The value is opencode's `auth.json` (its `github-copilot` entry, with
`refresh` and `access`) or `refresh`, `access` or `access_token` at the top
level. The GitHub token is the first of these that looks like one.

- A `gho_*` token (what current opencode stores) is sent as
  `Authorization: token GHO`. There is nothing to refresh.
- A legacy `ghu_*` token is exchanged at
  `https://api.github.com/copilot_internal/v2/token` for a short-lived
  Copilot session token, sent as `Authorization: Bearer SESSION`, and
  exchanged again before the session token's `expires_at`.

### oauth-xai

For xAI (Grok):

```sh
dicer proxy oauth xai > ./xai-oauth.json
dicer proxy secret create xai-1 --host api.x.ai \
  --type oauth-xai --value-file ./xai-oauth.json
rm ./xai-oauth.json
```

The value is the JSON `dicer proxy oauth xai` prints, or any JSON object
with `access_token` and `refresh_token`. Optional fields are
`token_endpoint` (default `https://auth.x.ai/oauth2/token`), `client_id`,
and `expires_at` or `obtained_at` with `expires_in`; without them the
expiry is the access token's `exp` claim if it is a JWT.

Requests get `Authorization: Bearer ACCESS`. Refresh is a form POST of
`grant_type=refresh_token`, the refresh token and the client id to
`token_endpoint`.

`dicer proxy oauth xai` runs the authorization code flow with PKCE. It
reads the endpoints from `https://auth.x.ai/.well-known/openid-configuration`
(falling back to `/oauth2/authorize` and `/oauth2/token`), listens on
`127.0.0.1:56121` (`--port`) for the redirect to `/callback`, prints the
URL to open on stderr, and prints the adoptable JSON on stdout:

```json
{
  "type": "oauth-xai",
  "access_token": "...",
  "refresh_token": "...",
  "id_token": "...",
  "token_type": "Bearer",
  "token_endpoint": "https://auth.x.ai/oauth2/token",
  "client_id": "b1a00492-073a-47ea-816f-4c329264a828",
  "obtained_at": "2026-12-10T12:34:56Z",
  "expires_at": "2026-12-10T18:34:56Z"
}
```

If the browser runs on another machine and cannot reach the callback,
paste the code, or the whole URL it was redirected to, on stdin. The client
id defaults to the public client of xAI's Grok CLI and the scope to `openid
profile email offline_access grok-cli:access api:access`; `--client-id`,
`--issuer` and `--scope` change them.

### oauth-client-creds

For services that issue tokens with the OAuth client credentials grant:

```json
{
  "token_endpoint": "https://auth.example.com/oauth/token",
  "client_id": "my-client",
  "client_secret": "...",
  "scope": "read write"
}
```

`scope` (a string or a list) and `audience` are optional. The proxy gets a
token as soon as the secret is created, keeps it in memory only, and gets a
new one before it expires. The client authenticates with HTTP Basic first
and, if the endpoint answers 400 or 401, with the credentials in the form
body, then keeps using whichever worked. Requests get `Authorization:
Bearer ACCESS`.

### github-app-user

A GitHub App user access token, for "act as the user" API calls:

```sh
dicer proxy oauth github-app-user --client-id Iv1.xxxxx > ./gh-user.json
dicer proxy secret create gh-user --host api.github.com \
  --type github-app-user --value-file ./gh-user.json
```

`dicer proxy oauth github-app-user` runs GitHub's device flow (enable it in
the app's settings): it prints the verification URL and code on stderr,
waits for approval and prints:

```json
{
  "type": "github-app-user",
  "client_id": "Iv1.xxxxx",
  "access_token": "ghu_...",
  "refresh_token": "ghr_...",
  "token_type": "bearer",
  "token_endpoint": "https://github.com/login/oauth/access_token",
  "expires_at": "2026-12-10T20:34:56Z",
  "refresh_token_expires_at": "2027-06-10T12:34:56Z",
  "obtained_at": "2026-12-10T12:34:56Z"
}
```

`--github-url https://github.example.com` targets GitHub Enterprise Server,
and `--scope` passes a scope.

The value is that JSON or any JSON object with `access_token`. With
`refresh_token`, `client_id` and `expires_at` the token is refreshed by a
form POST of `grant_type=refresh_token` to `token_endpoint` (adding
`client_secret` if the value has one); otherwise it is used until it
expires. Requests get `Authorization: Bearer ACCESS`.

### github-app

Lets a VM clone and push over HTTPS with a GitHub App's installation
tokens, without holding a token or the app's key:

```yaml
app_id: 12345
private_key_file: /etc/dicer/github-app.pem
# or the PEM inline:
# private_key: |
#   -----BEGIN RSA PRIVATE KEY-----
#   ...
api_endpoint: https://api.github.com
# installation_id: 678
```

```sh
dicer proxy secret create reviewfn --host github.com \
  --type github-app --value-file ./gh-app.yaml
dicer proxy allow ci-1 --host github.com --secret reviewfn
```

The value is YAML or JSON. With `private_key_file` only the path is stored
in the proxy state; the key is read from it each time a token is minted, so
it can be replaced on disk. A relative path is taken relative to the
directory of the `--value-file`. With `private_key` the PEM is stored in
the sealed state. For GitHub Enterprise Server set `api_endpoint` to the
API root, for example `https://github.example.com/api/v3`.

For each request the proxy takes the owner and repository from the path
(`/OWNER/REPO.git/...`, or `/repos/OWNER/REPO/...`), signs an RS256 app
JWT, looks up the app's installation for that repository, mints an
installation token and sends `Authorization: Basic
base64(x-access-token:TOKEN)`, which git accepts. Installations are cached
per owner and tokens per installation until five minutes before they
expire. With `installation_id` the lookup is skipped, which also allows
paths that name no repository. A repository the app is not installed on
gets 502 and `the GitHub App is not installed for OWNER` in the log.

## Guest helper

`dicer-agent proxy` (also reachable as `slicer-agent proxy`) is the guest
side of the proxy. Its transparent helper sends a VM's traffic through the
proxy without `HTTP_PROXY` settings, for programs that ignore them. It needs
the `iptables` package, which the dicer-systemd image includes, and a host
group in isolated mode whose rules leave only the proxy reachable:

```yaml
config:
  host_groups:
    - name: sbox
      dns_servers: ["127.0.0.1"]
      network:
        mode: isolated
        drop: ["0.0.0.0/0"]
      proxy: {}
```

The guest has to trust the proxy's certificate: the helper verifies the
proxy's TLS port against the guest trust store, which holds the group's CA
after boot, plus /runner/ca.crt.

### Install

As root in the VM, for example from userdata:

```sh
dicer-agent proxy install 192.168.222.1 --token "$PROXY_TOKEN"
```

Options: `--https-port` (default 3129), `--http-port` (default 3128) and
`--dns=false` to leave DNS alone. Without an address or `--token`, both are
taken from `HTTPS_PROXY` or `HTTP_PROXY` in the environment
(`https://proxy:TOKEN@192.168.222.1:3129`). Running `install` again updates
the settings and keeps the tunnels.

`install` stores its settings in /etc/dicer-agent/proxy.json (mode 0600, as
it holds the token) and starts `dicer-proxy-helper.service`, which runs
`dicer-agent proxy serve` and is enabled for later boots. The helper:

- adds a `DICER-PROXY` chain to the nat table's `OUTPUT` that redirects all
  outbound IPv4 TCP to the helper, except traffic to loopback, to the proxy,
  to the guest's own addresses and to the subnets of its interfaces (read
  when the helper starts or reloads), and except the helper's own sockets
  (firewall mark 0xd1ce);
- for each redirected connection reads the original destination
  (`SO_ORIGINAL_DST`) and takes the host name from the TLS ClientHello's SNI
  or the HTTP `Host` header, falling back to the destination IP when the
  client sends neither within 0.5 seconds (as with protocols where the server
  speaks first). It then connects to the proxy's TLS port, sends
  `CONNECT host:port` with `Proxy-Authorization: Basic` (user `proxy`, the
  token as password), and copies the data both ways;
- answers DNS on 127.0.0.1:53 (UDP and TCP) by sending each query to
  `https://cloudflare-dns.com/dns-query` (DNS over HTTPS, RFC 8484) through
  the proxy, so the proxy needs to allow `POST` to that host. DNS packets
  sent elsewhere on port 53 are redirected to it too. /etc/resolv.conf is
  set to `nameserver 127.0.0.1`; when systemd-resolved manages it, a
  resolved drop-in sends its queries to the stub instead. The guest agent
  leaves resolv.conf alone at boot while the helper manages it.

`install` also writes the proxy, as `http://proxy:TOKEN@IP:3128`, to
`HTTP_PROXY`, `HTTPS_PROXY` and `NO_PROXY` (with lower-case copies) in
/etc/environment, to /etc/apt/apt.conf.d/90dicer-proxy, and, when Docker is
installed, to the `proxies` key of /etc/docker/daemon.json (merged with the
rest of the file; restart Docker to apply it). These files are readable by
every user, so any user in the VM can see the token; the transparent
redirect lets any user use the proxy anyway.

`dicer-agent proxy status [--json]` shows the settings and whether the
helper runs. `dicer-agent proxy uninstall` stops and removes the service and
the firewall rules and puts back /etc/environment, the apt and Docker
settings and /etc/resolv.conf as they were. Both `install` and `uninstall`
can be run repeatedly.

Containers (Docker builds, for example) do not see the guest's trust store:
copy /runner/ca.crt into images that connect through the proxy.

### Tunnels

A tunnel listens on a local address and carries each connection through the
proxy to a fixed destination, which the proxy must allow (as a passthrough
rule for anything that is not HTTP or TLS):

```sh
sudo dicer-agent proxy tunnel add pg --listen 127.0.0.1:5432 db.internal.example.com:5432
sudo dicer-agent proxy tunnel list
sudo dicer-agent proxy tunnel remove pg
```

Tunnels are saved in the helper's settings and served by the running helper,
which reloads on `add` and `remove` (`systemctl reload
dicer-proxy-helper`).

### SSH and other single connections

`dicer-agent proxy connect HOST:PORT` connects its standard input and output
to HOST:PORT through the proxy, as an ssh `ProxyCommand`:

```sh
ssh -o ProxyCommand='dicer-agent proxy connect %h:%p' user@bastion.internal.example.com
```

Root uses the settings file directly. Other users go through the helper's
socket, /run/dicer-proxy-helper.sock, so the helper must be running.

### Guest helper differences from SlicerVM

- All outbound TCP is redirected, not only ports 80 and 443, so connections
  to other ports also go through the proxy as `CONNECT host:port`.
- Only IPv4 is redirected; DicerVM guests have no IPv6 route.
- The DNS stub is on by default; `--dns=false` turns it off.
- `HTTP(S)_PROXY`, apt and Docker get the plain HTTP port with the token, not
  the TLS port, as some clients do not support HTTPS proxies.

## Commands

The management commands go through the daemon's `/proxy/v1` API and take
the usual `--url`, `--token` and `--token-file`, except that `client create
--token` sets the new client's token.

- `proxy client create NAME [--token T]`: prints only the token.
- `proxy client list [--json]`, `proxy client delete NAME`.
- `proxy allow CLIENT --host H [--secret S] [--method M]... [--path P]...
  [--port N]... [--ttl 1h] [--passthrough]`. Adding a rule with the same
  host, methods, paths, ports and passthrough as an existing one updates
  that rule's secret and expiry.
- `proxy rules CLIENT [--json]`.
- `proxy revoke CLIENT --host H`: removes every rule for H. With any of
  `--method`, `--path`, `--port` or `--passthrough` it removes only the
  rule created with the same flags.
- `proxy secret create NAME --host H [--type TYPE] (--value V |
  --value-file F) [--force]`, `proxy secret list [--json]`, `proxy secret
  delete NAME`. See "Secret types" for the types.
- `proxy oauth xai [--port 56121] [--client-id ID] [--issuer URL]
  [--scope S]` and `proxy oauth github-app-user --client-id ID
  [--github-url URL] [--scope S]`: log in on this host and print JSON to
  adopt. They do not talk to the daemon.

## Files

In `<state-dir>/proxy` (mode 0700):

- `state.json`: clients (token SHA-256 hashes, not tokens), secrets and
  rules, sealed with AES-256-GCM. The data key is random and stored
  encrypted with the master key. A wrong master key stops the proxy at
  startup with `Open sealed proxy state ...: unwrap data key: cipher:
  message authentication failed`.
- `mk`: the master key, 64 hex digits, created 0600 with the first state.
  An existing state with a missing key is an error rather than a new key.
- `proxy-G.crt` and `proxy-G.key`: host group G's listener certificate,
  reissued when the CA or the names change or it expires within 7 days.

## Admin API

The daemon serves `/proxy/v1/*` on its own API, with the same
authentication. When no host group has a proxy, every route answers 503
`{"error":"proxy is not running: ..."}`.

Besides the SlicerVM routes, `GET /proxy/v1/info?hostgroup=G` returns
where group G's proxy listens, for clients that configure guests (the agent
launchers do):

```json
{"bind": "192.168.222.1", "http_port": 3128, "https_port": 3129, "hostgroup": "sbox", "mode": "strict"}
```

An unknown group or one without a proxy gets 404. Without `hostgroup` the
only proxy is returned, or 400 when several groups have one.

## Differences from SlicerVM

- `oauth-claude` documents what it does to headers: it removes `x-api-key`
  and adds the OAuth beta flag to `anthropic-beta`.
- The JSON printed by `proxy oauth xai` also has `client_id` and
  `expires_at`.
- Every adopted type accepts endpoint and client id overrides in its value.
- `github-app` reads `private_key_file` again for every mint and resolves a
  relative path against the value file's directory.
- The OAuth client details of Claude Code, Codex and the Grok CLI are
  taken from public sources and may change upstream; the overrides above
  are the way around that.
- Inner requests are HTTP/1.1 only. WebSocket frames are passed through
  without inspection once the handshake is allowed.
- A secret is only injected for requests to its own host.
- Files live under the daemon's state directory, not the working
  directory.
