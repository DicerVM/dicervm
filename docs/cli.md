# The dicer command-line client

The `dicer` binary runs the daemon (`dicer up`) and is also a client for the
daemon's REST API. The client commands follow the SlicerVM `slicer` CLI:
`slicer vm exec dev -- uname -a` becomes `dicer vm exec dev -- uname -a`.

## Connecting

Every client command accepts `--url`, `--token` and `--token-file`. Without
flags the client reads `DICER_URL`, `DICER_TOKEN` and `DICER_TOKEN_FILE`, then
`SLICER_URL`, `SLICER_TOKEN` and `SLICER_TOKEN_FILE`. The default URL is
http://127.0.0.1:8080. When no token is given, /var/lib/dicer/auth/token is
used if it is readable.

The URL may be a Unix socket path (`/run/dicer.sock`, `./api.sock`,
`unix:///run/dicer.sock`). The daemon does not check tokens on a Unix socket.
https URLs are not supported yet.

## Logging

Status messages go to stderr through `tracing`, with a level (`INFO`,
`WARN`, `ERROR`) and no timestamps. Command output (tables, hostnames,
tokens) goes to stdout. `--log-level` takes a filter such as `debug` or
`warn`; without it `DICER_LOG`, then `RUST_LOG`, is used, and the default
shows the client's info messages and warnings from everything else.
`dicer up` logs with timestamps.

## VM references

Wherever a command takes a VM, it accepts either the hostname (`sbox-1`) or a
friendly name, which is the `name=<value>` tag set with `vm add --name`. The
client lists the VMs and uses the one whose hostname or name matches.

## Commands

Top level:

- `dicer info [--json]`: client and daemon versions and platform.
- `dicer version`: client version, and the daemon version when reachable.
- `dicer ls`: same as `dicer vm list`.
- `dicer cp`, `dicer shell`, `dicer bg ...`, `dicer relaunch`, `dicer ready`:
  shortcuts for the `vm` subcommands of the same name.
- `dicer secret create|list|update|remove`.
- `dicer worktree push|pull|list` (alias `dicer wt`): move a git worktree
  into a VM and its commits back (see "worktree" below).
- `dicer up CONFIG [--force] [--suspend-on-shutdown]`: run the daemon (see
  docs/running.md and "up --force" below).
- `dicer new HOSTGROUP`: print a config file (see "new" below).
- `dicer service generate [CONFIG] [--suspend-on-shutdown]`: print or
  install a systemd unit.
- `dicer image list|remove|wipe` and `dicer disk list|export`: host-side
  admin commands that talk to containerd directly (see "image and disk").
- `dicer ca init --hostgroup G [--force]` and `dicer ca issue --hostgroup G
  --host H [--out PREFIX] [--days N]`: create a host group's CA and issue
  certificates from it. These work on the daemon's state directory
  (`--state-dir`, default /var/lib/dicer) without contacting the daemon, so
  they need root. See docs/running.md.
- `dicer proxy client|allow|rules|revoke|secret ...` manage the egress
  proxy's clients, rules and secrets through the daemon, which runs the
  proxy for host groups with `proxy:`. `dicer proxy oauth xai
  [--port 56121]` and `dicer proxy oauth github-app-user --client-id ID
  [--github-url URL]` log in on the host and print JSON to adopt with
  `secret create --type oauth-xai|github-app-user --value-file`; they do
  not need the daemon. See docs/proxy.md for the secret types.

- `dicer claude|codex|opencode|copilot|amp|pi [PATH|VM]` and `dicer
  workspace [PATH|VM]` (alias `ws`): run a coding agent, or a plain shell,
  in a VM of its own. Without an argument they provision a VM and stop; with
  a directory they copy it in and attach; with a VM hostname or name they
  attach to it again. Flags: `--hostgroup`, `--uid`, `--timeout 5m`,
  `--tmux none|local|remote`, `--name`, `--tag k=v`, `--worktree [PATH]`
  (`--wt`), `--rm`, `--copy-credentials`, `--login`, `--credentials FILE`,
  `--adopt-host-credentials`. Credentials stay on the host and reach the
  agent's API through the egress proxy (docs/agents.md).

`new`, `service`, `image`, `disk`, `vm route` and `proxy oauth` work
without a running daemon; `disk` asks the daemon about VM states when it
can reach it.

`dicer vm` (alias `dicer v`):

- `list` (aliases `ls`, `l`) `[--tag T | --tag-prefix P] [--json]`
- `group [--json]`: host groups.
- `describe HOST [--json]`
- `health HOST [--json]`: agent health; does not wait.
- `logs HOST [--lines N]`: serial console log; `--lines 0` prints all of it.
- `top [HOST] [--json]`: one table of guest resource usage. Rates are measured
  over one second.
- `add [GROUP]` (alias `launch`): `--name`, `--cpus`, `--ram-gb`, `--ram-mb`,
  `--ram-bytes`, `--tag k=v` (repeatable), `--persistent[=false]`, `--rm`,
  `--userdata`, `--userdata-file`, `--ssh-key`, `--import-user`, `--secret`,
  `--ip`, `--network none`, `--allow`, `--drop`, `--wait`, `--wait-userdata`,
  `--timeout`, `--shell`, `--json`, `--quiet`. GROUP may be left out when the
  daemon has one host group. Prints the hostname and IP.
- `delete HOST [GROUP] [--force]` (aliases `rm`, `remove`)
- `shutdown HOST [--reboot] [--force]`
- `pause HOST`, `resume HOST`, `suspend HOST`
- `restore HOST [--wait] [--timeout D]`
- `relaunch HOST [--wait] [--timeout D] [--json]`
- `ready HOST [--agent | --userdata] [--timeout 5m] [--interval 100ms]`
- `tag list HOST`, `tag add HOST --tag T...`, `tag remove HOST --tag T...`,
  `tag replace HOST [--tag T...]`, `tag name HOST NAME`
- `exec HOST [--uid --gid --cwd --shell --env K=V --stdin --tty] [--] CMD [ARGS...]`
- `cp SRC DST [-r] [--mode binary|tar] [--uid --gid --permissions] [--exclude G]`
- `shell HOST [--uid --gid --cwd --shell --bootstrap CMD]`
- `forward HOST -L SPEC...`
- `bg exec|list|info|logs|kill|wait|remove`
- `commit HOST [--tag T] [--label k=v] [--cache-key K] [--memory] [--json | --quiet]`
- `commit list [--tag T] [--cache-key K] [--source HOST] [--mode M] [--json]`
- `commit delete ID`
- `fork COMMIT [--no-wait] [--timeout D] [--rm] [--name N] [--tag T]
  [--replace-tags] [--secret S | --no-secrets] [--fixup F | --no-fixups]
  [--cpu N] [--ram-mb N | --ram-gb N] [--network none] [--allow C | --no-allow]
  [--drop C | --no-drop] [--json | --quiet]`
- `route CONFIG [--os linux|darwin] [--host-ip IP]`: prints the `ip route add`
  (or macOS `route add`) commands that send each bridge-mode host group's
  subnet through the DicerVM host. Run them on the other machine, never on the
  host itself. This command reads the config file and does not contact the
  daemon.

## exec

The command runs through `/bin/bash -lc` by default, so pipes and `&&` work in
a single quoted argument. `--shell ""` runs the program directly. Without
`--uid` the command runs as the guest's default non-root user; `--uid 0` is
root. stdout and stderr are streamed as they arrive and the client exits with
the command's exit code.

Local stdin is sent to the command when it is a file, or a pipe or socket that
already has data or has been closed. An idle pipe is ignored. `--stdin` always
attaches it and `--stdin=false` never does. Input is streamed while the
command runs.

`--tty` (`-t`) runs the command on a terminal in the guest, for programs that
need one (editors, `top`, REPLs, `sudo` prompts). stdout and stderr arrive
merged, the local terminal is put in raw mode while the command runs, window
size changes are passed on, and Ctrl+] detaches. The exit code is still the
command's. It goes over the shell WebSocket rather than the exec API, so it
needs a DicerVM guest agent.

## cp

One side is `HOST:path`, the other a local path. Placement follows `cp`: a
file copied to an existing directory, or a path ending in `/`, lands inside
it under its own name, and so does a directory copied to an existing
directory. A source ending in `/.` copies the directory's contents. Uploads
detect directories by themselves; downloads accept a file or a directory
unless `--mode` is given. `--permissions`, `--uid` and `--gid` apply to files
written in the VM; `--permissions` also sets the mode of a downloaded file.

## shell

Opens a terminal in the VM over a WebSocket. The local terminal is put in raw
mode, window size changes are sent to the guest, and Ctrl+] ends the session.
When stdin is not a terminal, its contents are typed into the shell and an
end-of-file (Ctrl+D) is sent after them.

`--bootstrap CMD` types CMD and Enter into the shell as soon as it is open,
for example `--bootstrap 'tmux attach -t demo'`. The shell stays open after
the command, unless the command itself ends it (`--bootstrap 'htop; exit'`).

## forward

Each `-L` spec opens a local listener; every accepted connection gets its own
WebSocket to the guest agent, which dials the target inside the VM. Specs can
also be given without `-L`. Forms:

- `8080:127.0.0.1:80`: listen on 127.0.0.1:8080, connect to 127.0.0.1:80.
- `0.0.0.0:8080:127.0.0.1:80`: choose the listen address.
- `127.0.0.1:3000`: same port on both sides.
- `0:127.0.0.1:80`: a random free local port.
- `2375:/var/run/docker.sock` or `127.0.0.1:2375:/var/run/docker.sock`: a TCP
  listener for a Unix socket in the guest.
- `/tmp/docker.sock:/var/run/docker.sock`: a local Unix socket for a guest
  Unix socket.
- `/tmp/web.sock:127.0.0.1:80`: a local Unix socket for a guest TCP port.

The listening addresses are printed, and forwarding runs until Ctrl+C.

## bg

`bg exec` runs the command directly by default (no shell). Pass the program
and its arguments as separate words, use `-c PROG -a ARG...`, or `--shell
/bin/bash` with one quoted command. `--json` prints the launch response with
its `exec_id`; `--follow` streams the output and exits with the command's exit
code. `bg logs --follow --from-id N` resumes a stream. `bg kill` sends
`--signal` (TERM) and escalates to KILL after `--grace` (5s). `bg wait` exits
0 once the command has exited, whatever its exit code, and fails on timeout.
`bg remove` frees the record of an exited command.

## worktree

`dicer wt push [VM] [PATH]` copies the git repository or linked worktree at
PATH (default `.`) into a running VM with a `.git` directory of its own. A
linked worktree's `.git` is a file pointing at the host repository, so
copying it would break git in the VM. Instead the current branch is cloned
into a staging directory on the host (`--depth N` keeps only N commits), and
the clone is cleaned up before it is sent:

- no hooks, and no remotes except `origin`, which points at the https form
  of the branch's upstream remote (or of `origin`): `git@host:o/r.git` and
  `ssh://` URLs are rewritten and credentials in URLs are dropped. Local
  remotes are left out.
- `user.name`, `user.email` and a few harmless settings (`core.autocrlf`,
  `pull.rebase`, `push.default` and similar) are copied from the host;
  credential helpers, URL rewrites and other config are not.
  `commit.gpgsign` and `tag.gpgsign` are set to false, as the VM has no
  signing keys.

The working tree goes with it: tracked files (with uncommitted changes) and
untracked files that `.gitignore` does not ignore. Untracked files matching
`.dicerignore` (gitignore syntax, at the top of the worktree) stay on the
host. Staged and unstaged changes both arrive as unstaged changes. Files
are owned by the guest's default user. Submodule contents are not copied.

The worktree lands at the same path under the guest's home as it has under
the host's home (`~/src/app` goes to `/home/ubuntu/src/app`), or under the
guest's home by its directory name when it is outside the host's home. The
environment variable `DICER_WT_ROOT` replaces the guest's home in that rule.
An existing directory there is only replaced with `--force`. When git is
missing in the VM, it is installed as root with apt-get, apk or dnf.

Push records the branch, the commit it starts from and the host's
uncommitted state in `.git/dicer/worktree.json` in the VM, and tags the VM
with `wt.repo`, `wt.branch`, `wt.base`, `wt.path`, `wt.hostpath` and
`wt.client` (user@host).

Without VM, `--launch` creates one first: `--hostgroup` (needed when the
daemon has several groups), `--tag k=v` (repeatable), `--persistent`
(default true) and `--rm`. If the push into a launched VM fails, the VM is
deleted. Without VM and without `--launch`, `--tag` picks the one VM with
those tags. With a single argument, it is the VM when a VM has that name,
otherwise the path.

`dicer wt pull [VM] [PATH]` brings the work back to the host worktree at
PATH:

1. It refuses when the host worktree has uncommitted changes that differ
   from those it had at the push (or at the last pull), unless `--force`
   is given. Do not edit the host worktree while a VM holds it.
2. The VM's commits since the base are bundled with `git bundle`, copied
   out and fetched into `refs/dicer/<vm>/<branch>`. No other host refs are
   touched.
3. The host branch is fast-forwarded to the VM's HEAD. When that is not
   possible, pull stops and names the ref to merge by hand; `--force`
   saves the host's HEAD as `refs/dicer/<vm>/previous-head` and resets the
   branch to the VM's. `--no-merge` stops after step 2.
4. The VM's working tree is copied over the host's: changed files are
   written, files the VM deleted are removed, ignored files are left alone,
   and the host index matches the new HEAD, so `git status` on the host
   shows what it shows in the VM. `--no-files` skips this and moves the
   branch with `git merge --ff-only` (or `git reset --hard` with `--force`)
   instead.

Without VM, pull uses the VM that holds the worktree at PATH pushed from
this user and machine, or the one VM matching `--tag`. `--verbose` (`-v`)
also prints the pulled commits and commands to review them. The host must
be on the branch that was pushed.

`dicer wt list [--tag k=v]` lists VMs with a pushed worktree, with their
repository, branch, base commit and path in the VM. A `*` marks the VM that
holds the worktree of the current directory.

The VM needs GNU tar for pull, and git (installed by push when missing).

## secret

`secret create NAME` takes the value from `--from-literal`, `--from-file` or
stdin. `--permissions` (default 0600), `--uid` and `--gid` set the file in the
guest under /run/dicer/secrets. `secret list -v` shows size, permissions and
ownership. `secret update NAME` needs a new value; ownership not given on the
command line is kept.

## new

`dicer new HOSTGROUP > dicer.yaml` prints a config in the slicer.yaml format
with one host group. The output is checked with the same parser `dicer up`
uses before it is printed. Flags:

- `--count N` (default 1; 0 creates VMs only through the API), `--cpu N`
  (alias `--vcpu`, default 2), `--ram N` in GiB (default 4),
  `--persistent[=true|false]` writes `persistent` (unset: the `count` VMs
  are persistent).
- `--dns IP` (repeatable) writes `dns_servers` (default 8.8.8.8 and
  1.1.1.1).
- `--net bridge|isolated|macvtap` (default bridge).
- Bridge mode: the bridge is `br<group>0` and the TAP prefix is the group
  name, both cut to fit Linux's 15-character interface names. `--cidr`
  gives the subnet; its first address becomes the gateway (default
  192.168.137.0/24, so gateway 192.168.137.1/24). An address that is not
  the network address is used as the gateway itself. `--range first-last`
  and `--address IP` (repeatable) limit which addresses VMs get.
- Isolated mode: `--isolated-range CIDR` picks the block VMs' /30s come
  from instead of one derived from the group name. `--cidr` is rejected.
- Macvtap mode: `mode: macvtap` is written, with `--parent IFACE`, `--cidr`
  (the LAN gateway, e.g. 192.168.1.1/24), `--range` and `--address` when
  given.
- `--allow RULE` and `--drop RULE` (repeatable): egress rules, each a CIDR or
  address with an optional `:PORT` (see "Allow and drop rules" in
  running.md).
- `--proxy` writes `proxy:` and `ca: {generate: true}`, so the daemon runs
  the egress proxy for the group (docs/proxy.md); use it with `--net
  isolated --drop 0.0.0.0/0`, and `--dns 127.0.0.1` for the guest proxy
  helper's DNS stub. `--proxy-bind ADDR[/PREFIX]`,
  `--proxy-deny-cidr CIDR` (repeatable) and `--proxy-mode strict|audit` set
  its fields.
- `--tap-prefix P`: TAP device prefix (at most 14 characters).
- `--image REF`: root filesystem image. The default is
  ghcr.io/dicervm/dicer-systemd:6.1-x86_64-latest, or the -aarch64- tag on
  arm64 hosts.
- `--api-port` (default 8080), `--api-bind` (default 127.0.0.1, or a socket
  path), `--socket PATH` (writes `api.socket`), `--api-auth[=false]`.
  Authentication defaults to on for TCP and off for a Unix socket.
- `--ssh-key KEY` (repeatable): a public key, or a path to a .pub file.
  `--find-ssh-keys[=false]` (default true) adds every key in ~/.ssh/*.pub.
  `--github USER` (alias `--import-user`) sets `github_user`.
- `--userdata-file FILE`: the file's contents are written as the group's
  `userdata`, so the config does not depend on the file afterwards.
- `--graceful-shutdown=false` writes `graceful_shutdown: false`.
  `--shutdown-timeout 90s` writes `shutdown_timeout`.

- `--storage-size SIZE` (e.g. 25G) writes `storage_size`; see "Root disk
  size" in running.md.

`--storage` other than devmapper, `--min` and `--ca` are rejected with an
error: DicerVM always keeps disks in containerd's devmapper snapshotter and
has no minimal image or CA support.

## service generate

`dicer service generate [CONFIG]` (default dicer.yaml) prints a systemd unit
that runs `dicer up CONFIG` with absolute paths for the binary and the
config. Flags: `--name` (default dicer), `--user` (default root; another
user runs dicer through `sudo -E` and needs passwordless sudo),
`--working-directory` (default the current directory), `--timeout-stop-sec`
(default 120). Arguments after `--` are added to `dicer up`, for example
`-- --force` or `-- --state-dir /var/lib/dicer2`.

The unit starts after network-online.target and containerd.service. When
dicer-thinpool.service exists (from `scripts/setup-devmapper.sh --service`)
it also starts after and requires that unit. `KillMode=mixed` lets the
daemon shut its VMs down before systemd kills what is left.

With `--install` (as root), the unit is written to
/etc/systemd/system/NAME.service, systemd is reloaded, and the service is
enabled and (re)started. An existing unit is only replaced with `--force`.

## image and disk

These commands talk to containerd in the `dicer` namespace directly and need
root.

- `image list [--json]`: each image with its digest, compressed size,
  whether it is unpacked into devmapper, and which VM disks and commits are
  built on it.
- `image remove IMAGE... [--force]`: removes images and lets containerd
  collect their content and snapshots. An image that disks or commits are
  built on (or that cannot be inspected) is only removed with `--force`;
  the disks keep working because their leases hold the snapshots, and the
  daemon pulls the image again when it needs it.
- `image wipe [--dry-run]`: removes every image nothing is built on and
  lists the ones it kept.
- `disk list [--json]`: VM root disks with the VM's state (from the daemon,
  when reachable), the snapshot key, device size, space used, the
  devmapper device and the image or commit the disk was made from.
- `disk export VM [--output FILE] [--force]`: copies the VM's root disk to
  a raw image file (default HOSTNAME.img). All-zero blocks are left as
  holes, so the file is sparse. The VM must be stopped: the daemon is
  asked, and when it cannot be reached the export is refused unless
  `--force` is given. `--force` also exports a running VM's disk, which may
  be inconsistent.

## up --force

`dicer up --force` cleans up after a daemon that did not exit cleanly before
starting. It refuses when something already answers on the config's API
address. It then kills Firecracker processes left in the run directory's
`vms/*` directories (only those whose command line names that directory's
API socket), and for every host group removes TAP devices named with the
group's TAP prefix (in bridge mode only TAPs on the group's bridge or on no
bridge), isolated-mode veth ends and `dicer-<tap>` namespaces, the group's
nftables chains in the `dicer` table, and the bridge. The daemon recreates
what it needs when it starts.

## Differences from slicer

- `vm fork` sets the friendly name with a tag update after the fork, because
  the fork API drops `name=` tags.
- `vm top` prints one table and exits.
- `vm cp` has no `.slicerignore` support; the agent launchers read
  `.dicerignore` or `.slicerignore` when copying a workspace.
- Secrets appear in the guest under /run/dicer/secrets, not
  /run/slicer/secrets, and there is no link from the old path.
- `vm exec --tty` runs over the shell WebSocket with DicerVM-only query
  parameters, so it needs the DicerVM guest agent.
- `ca init` and `ca issue` keep the CA in the daemon's state directory
  (`<state-dir>/ca/<group>`) instead of `./.slicer/ca/<group>` under the
  working directory.
- Clients older than cp-v1 fall back to legacy copy modes in slicer; dicer
  always uses cp-v1, which the DicerVM agent supports.
- `proxy client create --token T` sets the new client's token, so the API
  token has to come from `--token-file` or the environment there. There is
  no `proxy up`: the daemon runs the proxy (`proxy:` on a host group) and
  keeps its files in `<state-dir>/proxy`.
- The agent launchers hand the agent's login to the egress proxy instead
  of copying credential files into the VM; `--copy-credentials` copies
  them as slicer does. See docs/agents.md for the other differences.
- `worktree` keeps its metadata in `.git/dicer` and in `wt.*` tags, which
  slicer does not document, so worktrees pushed by one cannot be pulled by
  the other. It reads `.dicerignore` (untracked files only), refuses to
  pull into a host worktree changed since the push unless `--force` is
  given, brings staged changes in as unstaged ones, and installs git in
  VMs that lack it.
- `workspace up|down|push|pull|status`, `update` and `activate` print a
  "not implemented yet" error.
- `new` has no `--storage`, `--storage-size`, `--min` or `--ca`, inlines
  `--userdata-file`, and defaults the TAP prefix to the group name.
- `service generate` has no `--license-file`, and passes extra `dicer up`
  arguments given after `--`.
- `image` and `disk` work on containerd images and devmapper snapshots, as
  DicerVM has no image-file storage; `image wipe` keeps images that disks
  or commits are built on.
