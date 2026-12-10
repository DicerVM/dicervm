# DicerVM API contract

DicerVM serves the same REST API as SlicerVM. This document is the contract the
daemon (`dicerd`) and the guest agent (`dicer-agent`) are built against.

**Sources and priority.** The behaviour of the public, MIT-licensed SDKs wins over
everything else: `github.com/slicervm/sdk` (Go) and `@slicervm/sdk` (TypeScript).
Where the SDKs are silent, the SlicerVM docs' `openapi.yaml` (v0.1.71) fills in,
marked **[docs]**. Where the openapi file contradicts the SDKs, the SDKs win (listed
in [Known openapi errata](#known-openapi-errata)).

All JSON field names below are exact. `?` after a field means the Go SDK tags it
`omitempty`: omit it when empty/zero.

---

## 1. Transport

- **Mount point.** The API is served at `/`. The Go SDK overwrites the URL path, so
  a path prefix is not possible. Do not register trailing-slash variants.
- **Listeners.** TCP (`api.bind_address` + `api.port`, default `127.0.0.1:8080`) or a
  Unix socket (`api.socket`, or a `bind_address` that is a path). Over a Unix socket
  clients send `Host: unix` (Go) or `Host: localhost` (TS): ignore Host.
- **Auth.** `Authorization: Bearer <token>`. When auth is enabled, any other value
  gets 401. When auth is disabled, accept anything, including a bare `Bearer `
  (Go's exec paths always send the header, even with an empty token). There is no
  auth on Unix sockets and none on `/healthz`.
- **Path segments** are percent-decoded (TS encodes hostnames: `source%20%2F1`).
- **Errors** are JSON `{"error": "message"}` (an optional `"code"` is allowed). The SDKs
  keep the raw body, so the text matters more than the shape.
- **Times** are RFC 3339 (nanosecond precision is fine). Go `time.Duration` JSON fields
  are **integer nanoseconds**.
- **Durations in query strings** use Go `time.ParseDuration` syntax: `2m0s`, `1.5s`,
  `500ms`. The exception is background exec `wait-exit?timeout=`, which takes integer
  seconds.
- **Full duplex.** `POST /vm/{h}/exec?stdin=true` streams stdin in the request body
  while the response streams NDJSON. The server must start sending frames before
  the request body has ended.

### Status codes the SDKs branch on

| Situation | Status |
|---|---|
| `POST /secrets` name exists | 409 |
| `GET /vm/{h}/fs/stat` path missing | 404 |
| `GET /vm/{h}/cp` path missing | 404 |
| create node `?wait=` timed out (VM is then deleted) | 408 |
| cp with a mode the agent doesn't know | 400, body contains `invalid mode: <mode>` |
| legacy `cp` binary read of a directory | 400, body contains `must specify a file not a directory` |
| `POST /daemon/shutdown` | 202, exactly |
| background exec already reaped | 410 |
| `DELETE` of a running background exec | 409 |
| exec, cp, etc. on a paused VM | 409 **[docs]** |
| unknown VM | 404 |
| request exceeds host group limits | 400 |

---

## 2. Server

### `GET /info` → 200
```json
{"version":"0.1.0","git_commit":"abc123","platform":"linux","arch":"amd64"}
```
`platform` is the Go `GOOS` name and `arch` the `GOARCH` name (`amd64`, `arm64`).

### `GET|HEAD /healthz` → 200 `OK` (text/plain, no auth) **[docs]**

### `GET /metrics` → Prometheus text **[docs]**

### `POST /daemon/shutdown` → **202** (body ignored by clients)
Graceful daemon shutdown.

---

## 3. Host groups and nodes

Host groups come from the daemon config; the API cannot create them.

### `GET /hostgroup` → 200 `[]HostGroup`
```
HostGroup { name?, count?, max_count?, ram_bytes?, cpus?, arch?, gpu_count? }
```

### `GET /hostgroup/{group}/nodes` and `GET /nodes` → 200 `[]Node`
Query: `tag=<exact>` or `tag_prefix=<prefix>`, mutually exclusive.
```
Node {
  hostname, hostgroup?, ip, ram_bytes?, cpus?, created_at,
  last_agent_call? (RFC3339; omitted when zero), arch?, tags? []string,
  status? "Running"|"Paused"|"Stopped", persistent?, fork_finalisation_pending?
}
```
`ip` may be a CIDR (`192.168.137.2/24`). `last_agent_call` is the start time of the
most recent exec, shell, cp or forward.

### `POST /hostgroup/{group}/nodes[?wait=agent|userdata&timeout=<dur>]`
Request:
```
CreateNode {
  ram_bytes?, cpus?, gpu_count?, persistent?, disk_image? (non-empty → 400),
  import_user?, ssh_keys? []string, userdata?, ip?, tags? []string,
  secrets? []string, network? {mode? "native"|"none", allow? []string, drop? []string}
}
```
`network.allow`/`drop`: absent means inherit from the group; `[]` means clear.
`import_user`: a GitHub user whose keys are added (an invalid name → 400; a
failed fetch is logged and ignored).
Response 201 (Go also accepts 200):
```json
{"hostname":"sbox-1","hostgroup":"sbox","ip":"192.168.137.2/24","created_at":"…","arch":"amd64"}
```
The response may also carry `persistent`.
- `wait=agent`: return once the guest agent answers health.
- `wait=userdata`: also wait for userdata to finish.
- `timeout` defaults to `5m` when `wait` is set. When it passes, return 408 and delete the VM.
- Hostnames are `<group>-N`. Callers cannot choose them.

### `DELETE /hostgroup/{group}/nodes/{hostname}[?force=true]` → 200
```json
{"message":"Node deleted","disk_removed":"true"}
```
`disk_removed` is a **string**. On failure, put the reason in `"error"`. `force=true`
skips the graceful guest shutdown. Without it the guest gets up to the config's
`shutdown_timeout` (default 1m) to stop, unless `graceful_shutdown` is false.

### `POST /vm/{h}/relaunch` → 200 `CreateNodeResponse`
Starts a stopped persistent VM again.

---

## 4. Per-VM control plane

### `GET /vm/{h}` → 200 `VMDescription`
```
VMDescription = Node fields (flattened) + {
  storage?, image?, commit_id?, parent_commit_id?,
  network: { mode?, policy_source?, host_group: {allow:[],drop:[]},
             override?: {mode?,allow?,drop?}, effective: {allow:[],drop:[]} },
  open_agent_connections: int,
  bg_execs?: [ {exec_id, command?, pid?, state?, started_at?, exit_code?} ]
}
```
Omit `bg_execs` when the agent is unreachable; send `[]` when there are none.

### `GET /vm/{h}/tags` and `PATCH /vm/{h}/tags` → `{"hostname","tags":[]}`
PATCH body: `{add?:[], remove?:[], replace?:[], name?:string}`
- The update is atomic.
- `replace` cannot be combined with `add` or `remove` (400).
- `name` sets the tag `name=<value>`, replacing any existing `name=` tag. `""` removes it.
- `replace` keeps an existing `name=` tag unless the replacement list contains one.

### `GET|HEAD /vm/{h}/health` → 200 when the agent is ready, non-2xx otherwise
```
{ hostname?, agent_uptime? (ns), agent_version?, system_uptime? (ns),
  userdata_ran?, userdata_exit_code? (*int), ip? }
```
The TS SDK's `waitForAgent` polls until it gets a 2xx; `waitForUserdata` polls until
`userdata_ran` is true.

### `GET /vm/{h}/logs[?lines=N]` → 200
`{"hostname","lines":N,"content":"…"}` holds the serial console log.
- Default is 20 lines; `0` returns the whole file. **[docs]**

### `GET /nodes/stats` and `GET /node/{h}/stats` → 200 `[]NodeStat` (both return **arrays**)
```
NodeStat { hostname, ip, created_at, snapshot: Snapshot|null, error }
Snapshot (camelCase!) { hostname, arch, timestamp, uptime, totalCpus, totalMemory,
  memoryUsed, memoryAvailable, memoryUsedPercent, loadAvg1, loadAvg5, loadAvg15,
  diskReadTotal, diskWriteTotal, networkReadTotal, networkWriteTotal, diskIOInflight,
  openConnections, openFiles, entropy, diskSpaceTotal, diskSpaceUsed, diskSpaceFree,
  diskSpaceUsedPercent }
```

### Power and lifecycle (all return 200 with a text/plain or JSON acknowledgement)
- `POST /vm/{h}/shutdown` takes the action two ways. The Go SDK sends the query
  `?action=shutdown|reboot[&force=true]`. The TS SDK sends a JSON body
  `{"action"?: "shutdown"|"reboot"}` (`{}` by default) with no query.
  - The default action must leave a persistent VM `Stopped` and relaunchable.
  - A non-persistent VM is removed when it stops.
  - The guest gets up to the config's `shutdown_timeout` (default 1m) before
    the VMM is killed; `force=true` kills it straight away.
- `POST /vm/{h}/pause` and `/resume`.
- `POST /vm/{h}/suspend` takes a Firecracker snapshot to disk and stops the VMM. Persistent VMs only.
- `POST /vm/{h}/restore[?wait=agent&timeout=<dur>]`. With `wait=agent`, it returns
  only once the agent is ready.
  The guest clock is set to the host's through the agent after the restore.
- With `suspend_on_shutdown`, daemon shutdown (`POST /daemon/shutdown`,
  SIGTERM, SIGINT) suspends running persistent VMs the same way, and the
  next start restores them (or boots them from disk if the snapshot fails).

---

## 5. Commits and forks

- `POST /vm/{h}/commit`
  - Optional body `{mode? ""|"disk"|"memory", tags?, labels? {}, cache_key?}`.
  - Disk mode needs a **stopped persistent** VM; otherwise 409 `source VM must be stopped`.
  - Memory mode ("hot fork") needs a **running persistent** VM with a NIC and a
    guest agent that has `POST /v1/finalise` (409 otherwise; 400 for
    `network: none`; 501 on runtimes without snapshots). The VM is paused while
    its disk is committed and its memory and device state are snapshotted, then
    resumed.
  - Response 200:
    `{hostname, commit_id, status:"committed", parent_status, mode, tags?, labels?, cache_key?}`;
    `parent_status` is `stopped` (disk) or `running` (memory).
  - Commit IDs look like `cmt-<host>-<16 hex>`.
- `GET /vm/commits?tag=a&tag=b&cache_key=&source=&mode=` → 200
  `[]{commit_id, source_hostname, source_host_group, created_at, mode, tags?, labels?, cache_key?}`.
- `DELETE /vm/commits/{id}` → 200 `{"commit_id":"…","status":"deleted"}`.
- `POST /vm/commits/{id}/fork?wait=agent|none[&timeout=<dur>]`
  - Optional body (each key present only when set):
    `network {mode, allow, drop}`, `tags []`, `tag_mode "append"|"replace"`,
    `secrets []`, `persistent bool`, `fixups [] ⊆ {hostname, machine-id, ssh-host-keys}`,
    `vcpu int`, `ram_bytes int64`.
  - An empty list means "clear" (for `fixups`, "disable"); `fixups` also
    accepts `["all"]` and `["none"]`. `persistent` defaults to true.
  - Memory commits: the child resumes the captured RAM. `vcpu`/`ram_bytes`
    other than the source's, `network.mode: "none"` and anything short of all
    three fixups are 400. Until the agent has applied the child's identity
    (hostname, address and MAC on eth0, machine-id, SSH host keys, clock,
    entropy, secrets) the node shows `fork_finalisation_pending: true` and its
    TAP is down (network quarantine). `wait=agent` returns after
    finalisation; `wait=none` returns at once. A failed finalisation deletes
    the child (502 when waiting; 408 on timeout).
  - Response 200:
    `{hostname, source_hostname, commit_id?, status:"forked", parent_status:"unchanged", child_status, mode, persistent}`;
    `child_status` is `starting` with `wait=none`, else `running`.

---

## 6. Secrets

| Request | Response |
|---|---|
| `GET /secrets` | 200 `[]{name, size, permissions, uid?, gid?, modified_at?}`; values are never returned |
| `POST /secrets` `{name, data, permissions?, uid?, gid?}` | **201**; 409 if the name exists |
| `PATCH /secrets/{name}` `{data, permissions?, uid?, gid?}` | 200 |
| `DELETE /secrets/{name}` | 200 |

`data` is **base64**; invalid base64 gets 400. Secrets are granted per VM with the
`secrets` field on create or fork. They appear in the guest under `/run/dicer/secrets/<name>`
(SlicerVM uses `/run/slicer/secrets`; DicerVM keeps no link to it).

---

## 7. Exec

### `POST /vm/{h}/exec`
All parameters go in the query string:

| Param | Meaning |
|---|---|
| `cmd` | program |
| `args` | repeated, one per argument |
| `env` | repeated, `K=V` |
| `uid`, `gid` | Absent: the guest's default non-root user. `0`: root. |
| `cwd` | working directory (`~` means the user's home) |
| `shell` | if set, run `<shell> -lc "<cmd args…>"`; if empty, exec directly |
| `stdio` | `text` (default) or `base64` |
| `stdin` | `true`: the request body is the process's stdin (full duplex) |
| `buffered` | `true`: return one JSON object instead of NDJSON (stdin not allowed) |
| `background` | `true`: start a background exec (see 7.2) |
| `ring_bytes` | ring buffer size for background exec |
| `permissions`, `stdout`, `stderr` | accepted, ignored |

**Streaming response.** 200 `application/x-ndjson`, one JSON object per line, flushed
per frame:
```
{"type":"started","pid":123,"started_at":"…","timestamp":"…","exit_code":0}
{"type":"stdout","data":"aGVsbG8K","encoding":"base64","timestamp":"…","exit_code":0}
{"type":"stderr","data":"…","timestamp":"…","exit_code":0}
{"type":"exit","exit_code":0,"ended_at":"…","signal"?:"…","timestamp":"…"}
```
- Frame fields:
  `timestamp?, type?, pid?, encoding?, data?, started_at?, ended_at?, signal?, stdout?, stderr?, exit_code (always present), error?`.
- The Go client stops reading at the first frame with `type=="exit"`, a non-empty
  `error`, or a non-zero `exit_code`. So `exit_code` must be 0 on every non-terminal
  frame, and there must be exactly one terminal frame, sent last.
- When the process fails to launch, send a single terminal frame:
  `{"type":"exit","error":"…","exit_code":127}`.
- With `stdio=base64`, `data` is standard padded base64 and `encoding:"base64"` is set.

**Buffered response** (`buffered=true`). 200:
```
{stdout?, stderr?, encoding?, pid?, started_at?, ended_at?, signal?, exit_code, error?}
```

### 7.2 Background exec
- `POST /vm/{h}/exec?background=true&cmd=…` (no body) → **201**
  `{exec_id:"ex_…", pid, started_at, ring_bytes}`.
  - `ring_bytes` defaults to 1 MiB.
  - Returns 503 when the agent's ring budget is exhausted.
- `GET /vm/{h}/exec` → 200 `[]Info`.
- `GET /vm/{h}/exec/{id}` → 200 `Info`, or 410 once reaped.
  ```
  Info { exec_id, pid, command, args?, cwd?, uid?, started_at, running, exit_code?,
         signal?, ended_at?, bytes_written, bytes_dropped, next_id, ring_bytes }
  ```
- `GET /vm/{h}/exec/{id}/logs[?follow=true&from_id=N]` → NDJSON frames as in 7.1.
  - Each frame also carries a monotonically increasing `id` and base64 `data`.
  - Without `follow`, replay the ring and close.
  - With `follow`, stream until the process exits; the final frame has `type:"exit"`.
  - If `from_id` points into evicted data, first send
    `{"type":"gap","dropped_bytes":N,"dropped_frames":M,"message":"…"}`.
- `POST /vm/{h}/exec/{id}/kill`
  - Body: `{signal?:"TERM", grace_ms?:5000}`. Escalate to KILL after the grace period.
  - Response 200: `{exec_id, pid, running, signal_sent}`, where `signal_sent` contains the signal name.
- `GET /vm/{h}/exec/{id}/wait-exit[?timeout=<int s>]`
  - Default timeout 30 s, max 600 s.
  - Response 200: `{exec_id, running, exit_code?, signal?, ended_at?, timed_out}`.
- `DELETE /vm/{h}/exec/{id}`
  - 200 `{exec_id, reaped:true}`.
  - 409 while the exec is still running; 410 once it has been reaped.

---

## 8. Filesystem

- `GET /vm/{h}/fs/readdir?path=` → 200 `[]FSInfo`.
- `GET /vm/{h}/fs/stat?path=` → 200 `FSInfo`; 404 if missing. `stat /` must return 200.
- `POST /vm/{h}/fs/mkdir`, body `{path, recursive?, mode?}` → 200.
- `DELETE /vm/{h}/fs/remove?path=&recursive=true|false` → 200.

`FSInfo { name, type "file"|"directory"|"symlink", size, mtime (RFC3339 string), mode }`.
`mode` is the octal permission string, e.g. `"0644"`. `~` resolves to the default user's home.

### `GET /vm/{h}/fs/watch` (SSE)

| Param | Meaning |
|---|---|
| `paths` | repeated, required |
| `patterns` | repeated globs |
| `events` | repeated: `create`, `write`, `remove`, `rename`, `chmod`, `all` |
| `uid` | user for resolving `~` |
| `recursive` | `true` to watch subdirectories |
| `one_shot` | `true` to close after the first event |
| `debounce` | Go duration, default 200ms |
| `timeout` | Go duration |
| `max_events` | int |

`Last-Event-ID` is validated as a uint64; replay is not required.

The response is 200 `text/event-stream`:
```
id: 7
event: watch
data: {"id":7,"type":"write","path":"/tmp/x","timestamp":"…","size":12,"isDir":false}

```
A `: heartbeat` comment line is sent every 15 s.

---

## 9. File copy: `/vm/{h}/cp`

| Header | Direction | Meaning |
|---|---|---|
| `X-Slicer-File-Mode` | response | octal mode of a downloaded file (clients default to 0600) |
| `X-Slicer-Unpacked-Size` | request | sum of regular-file bytes in an upload |
| `X-Slicer-Source-Type` | response | `file` or `directory` (cp-v1) |
| `X-Slicer-Source-Name-Base64` | response | basename, base64 **RawURL, no padding** (cp-v1) |

### Legacy modes (TS SDK; Go `ReadFile`/`WriteFile`). Missing `mode` means `binary`.

**Downloads**
- `GET ?path=&mode=binary` returns the raw bytes plus `X-Slicer-File-Mode`.
  - 404 if the path is missing.
  - 400 `must specify a file not a directory` if it is a directory.
- `GET ?path=&mode=tar` returns a ustar archive of the directory's **contents**.
  Entry names are relative to the directory (`a.txt`, `sub/b.txt`).

**Uploads**
- `POST ?path=&mode=binary[&uid&gid&permissions=0644]`, octet-stream body. Writes
  exactly `path` and creates missing parents.
- `POST ?path=&mode=tar[&uid&gid&permissions&exclude=…]`, x-tar body. Extracts into
  the directory `path`. Regular files and directories only.

### cp-v1 (Go `CpToVM` / `CpFromVM`). Adds `copy_semantics=cp-v1`; modes `cp-v1-binary`, `cp-v1-tar`, `cp-v1-recursive`.

**Upload:** `POST ?path=<dest>&mode=cp-v1-binary|cp-v1-tar&copy_semantics=cp-v1&source_name=<base>&source_type=file|directory[&copy_contents=true][&uid&gid&permissions][&exclude…]`

Where the upload lands:
- `dest` is an existing directory, ends in `/`, or is `~` → `dest/source_name`.
- `copy_contents=true` with a directory source → merge into `dest` instead.
- Otherwise → exactly `dest`, creating missing parents.
- A directory source onto an existing non-directory → 400.

**Download:** `GET ?path=&mode=<v1>&copy_semantics=cp-v1[&exclude…]`
- Always set `X-Slicer-Source-Type`. Set `X-Slicer-Source-Name-Base64` too, unless the
  path ends in `/.` or is `/`.
- `cp-v1-binary`: file bytes.
- `cp-v1-tar`: a tar of a directory's contents.
- `cp-v1-recursive`: file bytes for a file, or a tar for a directory.

### Chunked copy (Go `CpToVMChunked`)

Built from exec plus legacy cp, and needs a guest helper at
`/usr/local/bin/slicer-agent`:
1. `slicer-agent upload check` (exec, as root). Exit 0 with stdout containing
   `chunked-copy-v2` means manifest v2 is supported.
2. Chunks are uploaded with legacy binary cp to
   `<parent>/.slicer-upload-<32hex>/chunks/NNNNNN.chunk`, then `manifest.json`.
3. `slicer-agent upload finalise --manifest <p> --uid U --gid G`. On failure the
   client runs `upload abort` with the same arguments.

---

## 10. Interactive shell: WebSocket `GET /vm/{h}/shell?shell=&uid=&gid=&cwd=`

Returns 101. All messages are binary; text messages are ignored. Each frame is
`[type:u8][len:u32 BE][payload]`:

| Type | Name | Direction | Payload |
|---|---|---|---|
| 0x01 | DATA | both | terminal bytes |
| 0x02 | WINDOW_SIZE | client → server | `cols:u32 BE, rows:u32 BE` (sent on open and on resize) |
| 0x03 | SHUTDOWN | client → server | none |
| 0x04 | HEARTBEAT | client → server (every 30 s) | none |
| 0x05 | SESSION_CLOSE | server → client | none |

DicerVM extension (`dicer vm exec --tty`): when the URL carries `cmd`, the
PTY runs that command instead of a login shell. `args` and `env` may be
repeated as in exec, `shell` names the interpreter (`<shell> -lc "<cmd
args…>"`) and an empty or missing `shell` runs the program directly. Once the
command has exited and its output has been sent, the server sends a frame of
type 0x06 (EXIT) whose payload is the exit code as an i32 BE, then
SESSION_CLOSE. The SDKs never send `cmd`, so they never see EXIT.

---

## 11. Port forward: WebSocket `GET /vm/{h}/forward`

Upgrade headers:
- `X-Inlets-Upstream: host:port` or `unix:/path`
- `X-Inlets-Mode: local`
- `X-Inlets-Client-ID`

The server must answer **101**, then dial the upstream from inside the guest. There is
one WebSocket per TCP connection, and raw bytes travel in binary messages both ways.

---

## 12. Egress proxy admin `/proxy/v1/*`

The daemon runs the proxy itself for host groups with a `proxy:` block
(DicerVM extension) and serves these routes behind its usual token. When no
group has a proxy, every route answers 503 `{"error":"proxy is not
running: ..."}`. Clients, secrets and rules are shared by every group's
proxy. Errors are `{"error": "..."}`. See docs/proxy.md.

DicerVM extension: `GET /proxy/v1/info?hostgroup=G` answers 200 `{bind,
http_port, https_port, hostgroup, mode}` for group G's proxy, 404 when G
has none. Without `hostgroup` it returns the only proxy, or 400 when
several groups have one.

| Method & path | Status |
|---|---|
| `POST /proxy/v1/clients` `{name, token?}` | 201 `{name, token, created_at}`; 409 name or token taken; 400 bad name |
| `GET /proxy/v1/clients` | 200 `[{name, created_at}]` |
| `GET /proxy/v1/clients/{name}` | 200, the client's rules in match order; 404 |
| `DELETE /proxy/v1/clients/{name}` | 204 (rules go too); 404 |
| `POST /proxy/v1/secrets` `{name, host, type?, value, source_file?, force?}` | 201 with the secret (no value); 409 exists without `force`; 400 bad value (including adopted OAuth or GitHub App material that does not parse) or unknown type; adopted types get `adopted_at` set and `refreshed_at` on each refresh |
| `GET /proxy/v1/secrets` | 200 `[{name, host, type, created_at, updated_at, adopted_at, refreshed_at}]` |
| `DELETE /proxy/v1/secrets/{name}` | 204; 404 |
| `POST /proxy/v1/allows` `{client, host, secret?, methods?, paths?, ports?, ttl_seconds?, passthrough?}` | 201 with the rule; 404 unknown client or secret; 400 passthrough with secret/methods/paths, bad host, path, method or port |
| `DELETE /proxy/v1/allows/{client}/{host}` | 204 every rule for the host removed; 404 unknown client or no rule for the host |
| `POST /proxy/v1/allows/revoke` (same body, no TTL) | 204 the rule with the same host, methods, paths, ports and passthrough removed; 404 if none |

Rules are `{host, secret?, methods?, paths?, ports?, expires, passthrough?}`.
Unset times (`expires`, `updated_at`, ...) are Go's zero time
`0001-01-01T00:00:00Z`, as the SDKs expect. Hosts are lower-cased and
methods upper-cased when stored. A rule with the same tuple as an existing
one replaces it. Struct definitions: `sdk/proxy.go`.

---

## Known openapi errata

These are places where the SDKs and the openapi file disagree. The SDKs win.

| Item | openapi.yaml | What the SDKs need |
|---|---|---|
| fs `mtime` | int64 | RFC 3339 string |
| `/node/{h}/stats` | object | array |
| shutdown | query only | query (Go) or JSON body (TS), plus `force` |
| root `openapi.yaml` | missing `/vm/{h}`, tags, commits, `/daemon/shutdown` | all of these exist |
