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
- `dicer ca init --hostgroup G [--force]` and `dicer ca issue --hostgroup G
  --host H [--out PREFIX] [--days N]`: create a host group's CA and issue
  certificates from it. These work on the daemon's state directory
  (`--state-dir`, default /var/lib/dicer) without contacting the daemon, so
  they need root. See docs/running.md.
- `dicer up CONFIG`: run the daemon (see docs/running.md).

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

## secret

`secret create NAME` takes the value from `--from-literal`, `--from-file` or
stdin. `--permissions` (default 0600), `--uid` and `--gid` set the file in the
guest under /run/slicer/secrets. `secret list -v` shows size, permissions and
ownership. `secret update NAME` needs a new value; ownership not given on the
command line is kept.

## Differences from slicer

- `vm fork` sets the friendly name with a tag update after the fork, because
  the fork API drops `name=` tags.
- `vm top` prints one table and exits.
- Copy exclusion via `.slicerignore` is not supported.
- `vm exec --tty` runs over the shell WebSocket with DicerVM-only query
  parameters, so it needs the DicerVM guest agent.
- `ca init` and `ca issue` keep the CA in the daemon's state directory
  (`<state-dir>/ca/<group>`) instead of `./.slicer/ca/<group>` under the
  working directory.
- Clients older than cp-v1 fall back to legacy copy modes in slicer; dicer
  always uses cp-v1, which the DicerVM agent supports.
- `workspace`, `worktree`, `proxy`, the agent launchers (`claude`, `codex`,
  `opencode`, `amp`, `copilot`, `pi`), `new`, `service`, `image`, `disk`,
  `update` and `activate` print a "not implemented yet" error.
