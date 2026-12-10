# Running DicerVM

DicerVM needs root, /dev/kvm, containerd 2.x with a devmapper thin pool, and
a firecracker binary (v1.10 or newer) in PATH or passed with --firecracker.

Set up the thin pool and the containerd config once:

```sh
sudo scripts/setup-devmapper.sh --install --restart
```

Building needs protoc (for the containerd gRPC bindings). The Firecracker API
client is generated code committed under vendor/fc-api;
scripts/regen-fc-api.sh regenerates it (that script needs Node.js).

Build and start the daemon with the example config, which defines one host
group called sbox using the dicer-systemd image:

```sh
cargo build --release -p dicerd
sudo ./target/release/dicer up examples/dicer.yaml
```

`dicer new HOSTGROUP > dicer.yaml` writes a config for your own host group,
and `sudo dicer service generate --install dicer.yaml` runs the daemon as a
systemd service; see docs/cli.md. After an unclean exit (a killed daemon or
a host crash), `dicer up --force` removes the VMMs, TAPs, bridges and
firewall chains it left behind before starting.

The API listens on 127.0.0.1:8080. The token is written to
/var/lib/dicer/auth/token on first start. VM console logs go to
/var/log/dicer/<hostname>.txt.

Create a VM and run a command in it:

```sh
TOKEN=$(sudo cat /var/lib/dicer/auth/token)
curl -s -H "Authorization: Bearer $TOKEN" -X POST \
  "http://127.0.0.1:8080/hostgroup/sbox/nodes?wait=agent&timeout=60s" -d '{}'
curl -s -H "Authorization: Bearer $TOKEN" -X POST \
  "http://127.0.0.1:8080/vm/sbox-1/exec?cmd=uname&args=-a"
```

The SlicerVM SDKs work with SLICER_URL=http://127.0.0.1:8080 and
SLICER_TOKEN set to the token. The compatibility suites in tests/compat-go
and tests/compat-ts can be pointed at the daemon the same way.

For development without root or KVM, `dicer up --runtime local` runs each
"VM" as an in-process agent on the host. Commands run as the daemon's user
with no isolation.

## Root disk size

containerd's devmapper snapshotter creates every disk at the pool's
`base_image_size` (10GB with scripts/setup-devmapper.sh). A host group's
`storage_size` (e.g. `25G`; K, M, G and T are powers of 1024) makes its VMs'
disks larger:

- The daemon grows the thin device by reloading its device-mapper table,
  every time it hands the disk to a VM, because containerd activates devices
  at the base size again after a reboot.
- The guest agent grows an ext4 root filesystem online to fill the disk at
  boot (`EXT4_IOC_RESIZE_FS`, as `resize2fs` does). Other filesystems are
  left alone.
- A `storage_size` below `base_image_size` fails the create: disks cannot
  shrink. Lowering `storage_size` later leaves existing disks as they are.
- Commits and forks keep the size of the disk they came from, or grow to
  `storage_size` when that is larger.

Blocks are only allocated in the pool when the guest writes them, so a large
`storage_size` costs nothing until it is used; keep the pool's data size in
mind when the disks fill up.

## Stopping VMs

`graceful_shutdown` (default true) and `shutdown_timeout` (default `1m`) under
`config:` control how VMs are stopped. `shutdown_timeout` is a Go duration
such as `90s` or `2m`, or a plain number of seconds.

When the daemon exits (Ctrl+C, SIGTERM or `POST /daemon/shutdown`) and when a
VM is deleted, the guest is asked to shut down and gets up to
`shutdown_timeout` to do so before its Firecracker process is killed. With
`graceful_shutdown: false` both are immediate, which suits throwaway
sandboxes. Daemon shutdown stops all VMs at the same time, so a systemd unit
needs a stop timeout of a little more than one `shutdown_timeout`.

`dicer vm shutdown` (`POST /vm/{h}/shutdown`) always asks the guest first,
whatever `graceful_shutdown` says, and kills the VM when `shutdown_timeout`
runs out. `--force` (or `force=true`) skips the guest request, as does
`dicer vm delete --force`.

## Start-up VMs

A host group's `count: N` makes the daemon create `NAME-1` to `NAME-N` at
start-up when they do not exist. They are persistent unless the group sets
`persistent: false`: then they are ephemeral, removed when they stop or the
daemon exits, and created afresh at the next start. VMs created through the
API take `persistent` from the request.

## SSH keys

Each VM's default user gets the keys in `ssh_keys` under `config:`, the keys
of the GitHub user `github_user` (from `https://github.com/<user>.keys`), and
the request's `ssh_keys` and `import_user` (`dicer vm add --ssh-key`,
`--import-user`). Keys are fetched when the VM is created and cached for 5
minutes per user; duplicates (same type and key data) are dropped. A failed
fetch is logged and the VM is created without those keys. The
`DICER_GITHUB_URL` environment variable of the daemon replaces
`https://github.com`.

## Insecure registries

`insecure_registry` under `config:` lets the daemon pull images from
registries over HTTPS without certificate checks, or over plain HTTP:
`true` for every registry, or a list of `host[:port]` entries as they appear
in image references:

```yaml
config:
  insecure_registry: ["registry.lan:5000", "10.0.0.2"]
```

containerd's Transfer service has no skip-verify option, so for those
registries the daemon writes `<state-dir>/registry-hosts/<host>/hosts.toml`
(HTTPS with `skip_verify`, then HTTP) and points the pull at that directory.
For those pulls containerd's own registry config (`/etc/containerd/certs.d`)
is not read.

## Suspending VMs on shutdown

With `suspend_on_shutdown: true` under `config:` (or `dicer up
--suspend-on-shutdown`), daemon shutdown snapshots each running persistent
VM to `<state-dir>/snapshots/<hostname>/` instead of stopping it, the same
way `dicer vm suspend` does. Paused VMs are snapshotted too. The next
`dicer up` restores them, so processes, memory and tmpfs contents survive a
daemon restart or a host reboot. The guest clock is set to the host's after
the restore. A host group can override the setting with its own
`suspend_on_shutdown: true|false`.

- Ephemeral VMs and unfinalised memory forks are stopped as before and
  removed on the next start.
- The VMs are suspended in parallel, within `shutdown_timeout`. A VM whose
  snapshot fails is stopped the normal way; one still snapshotting when
  `shutdown_timeout` runs out is killed. Either way it boots from its disk
  on the next start.
- If a snapshot does not restore, the VM boots from its disk instead.
- A snapshot writes the VM's whole memory to disk, so the state directory
  needs room for it, and `shutdown_timeout` must allow for writing it.
- The systemd unit's `TimeoutStopSec` (`dicer service generate
  --timeout-stop-sec`, default 120) must exceed `shutdown_timeout`.
  `dicer service generate --suspend-on-shutdown` passes the flag to
  `dicer up`.
- Network interfaces are removed on shutdown and re-created on restore, so
  a guest's open TCP connections to the outside (and to the egress proxy)
  break and must reconnect.

## Trusted CAs in VMs

A host group can make its VMs trust extra certificate authorities, for
internal services or for an intercepting proxy:

```yaml
config:
  host_groups:
    - name: agents
      ca:
        generate: true
        files:
          - ./my-ca.pem
          - /etc/squid/ssl_cert/squid-ca.pem
```

With `generate: true` the daemon loads or creates the group's own CA in
`<state-dir>/ca/<group>/ca.crt` and `ca.key` (by default under
/var/lib/dicer; the directory is 0700 root). A generated CA is valid for
three years and is replaced at startup when it expires within seven days.
`files` lists PEM files, absolute or relative to the directory `dicer up` runs
in; every `CERTIFICATE` block in them is trusted. Both may be set. The files
are read when the daemon starts, and a missing or empty file stops it.

The certificates reach each VM with its boot configuration. At boot the guest
agent writes each one to /usr/local/share/ca-certificates/dicer-<short>.crt,
where `<short>` is the first 12 hex digits of the SHA-256 of the certificate,
runs `update-ca-certificates`, and writes all of them to /runner/ca.crt for
runtimes that ignore the system store (`NODE_EXTRA_CA_CERTS=/runner/ca.crt`
for Node.js, `REQUESTS_CA_BUNDLE` for Python requests). Installing only ever
adds: a CA dropped from the config stays trusted in VMs that already have it
until it is removed there.

On the host, `sudo dicer ca init --hostgroup G [--force]` creates the CA ahead
of time (or replaces it), and `sudo dicer ca issue --hostgroup G --host H
[--out PREFIX] [--days N]` issues a server certificate for a name or IP
address, written to PREFIX.crt and PREFIX.key. Both take `--state-dir` when
the daemon uses a different one.

Inside a VM, `dicer-agent ca list [--json]`, `ca show SHORT`, `ca remove
SHORT`, `ca wipe` and `ca install [FILE...]` manage the installed CAs, for
example `dicer vm exec vm-1 --uid 0 -- dicer-agent ca list`. `ca install`
without files fetches the group's CAs from the host again. Restart
long-running programs after a change so they reload the trust store.

The same CA is used by the group's egress proxy (`proxy:`, which turns on
`ca.generate`) to intercept HTTPS from the group's VMs; see docs/proxy.md.

## Allow and drop rules

A host group's `network.allow` and `network.drop` lists (and the per-VM
overrides of `dicer vm add --allow/--drop`, `POST /vm/add`'s `network`) limit
where VMs may connect. Each entry is a CIDR or an address, optionally with a
destination port: `10.0.0.0/8`, `1.2.3.4`, `192.168.222.1:3128` or
`10.0.0.0/8:443`. A port matches both TCP and UDP.

```yaml
config:
  host_groups:
    - name: sbox
      network:
        mode: isolated
        drop: ["0.0.0.0/0"]
        allow: ["192.168.222.1:3128", "192.168.222.1:3129"]
```

With only `drop`, everything else is allowed. With `allow`, everything not
allowed is dropped; DNS (TCP and UDP port 53) to the group's `dns_servers`
stays allowed unless a `drop` entry matches it. Where entries overlap, the
more specific one wins: a longer prefix beats a shorter one, and at the same
prefix an entry with a port beats one without (and `drop` beats `allow`). So
the example above lets VMs reach only ports 3128 and 3129 of 192.168.222.1,
and `allow: [10.0.0.0/8]` with `drop: [10.1.0.0/16]` keeps 10.1.0.0/16 out.
A group with a `proxy:` block gets the proxy's two ports added to `allow`
when the lists restrict traffic, so they need not be listed
(docs/proxy.md).

The rules are enforced on the host in the `ip dicer` nftables table: in a
`vm-<tap>` chain for traffic the host forwards, and in `vm-<tap>-in` for
traffic to the host's own addresses (such as a proxy bound to a dummy
interface). `dicer vm describe` (`GET /vm/{hostname}`) shows the effective
lists, with addresses as `1.2.3.4/32` and ports as `1.2.3.4/32:3128`. The
lists are not applied in macvtap mode.

## Macvtap networking

`network.mode: macvtap` puts a host group's VMs directly on the LAN of a host
interface, as if they were separate machines plugged into the same switch:

```yaml
config:
  host_groups:
    - name: lan
      count: 1
      network:
        mode: macvtap
        parent: eth1             # optional
        gateway: 192.168.1.1/24  # the LAN's router, with the LAN prefix
```

`parent` is the host interface to attach to. Without it the daemon uses the
interface of the IPv4 default route. `gateway` is the LAN router's address
with the LAN's prefix length; it becomes the VMs' default gateway. Addresses
come from a static pool: `range` (`first-last`) or `addresses` when given,
otherwise the last 35 host addresses of the subnet, which for a /24 is .220 to
.254. Keep the pool out of the router's DHCP range. `vm add --ip` may pick any
free address of the subnet. DNS servers are `dns_servers`, as in the other
modes (8.8.8.8 and 1.1.1.1 by default). Each VM's MAC address is derived from
its group and hostname, so it stays the same across restarts and can be used
for reservations on the router.

The host cannot reach macvtap VMs over the network, and they cannot reach the
host's own addresses on the parent: Linux never passes frames between a
macvlan device and its parent. The daemon talks to the guest agent over
vsock, so `vm exec`, `cp`, `shell` and `forward` work as usual; use `vm
forward` to reach a VM's ports from the host. VMs on the same parent can reach
each other. There is no NAT, and the `allow`/`drop` lists are not enforced in
this mode, since the traffic never passes through the host's IP stack.

Firecracker can only attach to TUN/TAP devices, not to the `/dev/tapN`
character device of a real macvtap. So each VM gets a TAP device for
Firecracker and a macvlan device (named `dmv` plus eight hex digits) on the
parent that carries the guest's MAC address, and tc ingress filters with a
`mirred` redirect move every frame between the two in both directions. The
effect matches macvtap, at the cost of needing the `macvlan`, `sch_ingress`,
`cls_u32` and `act_mirred` kernel modules, which stock distribution kernels
ship. DHCP from the LAN router, which SlicerVM offers when `gateway` is left
out, is not supported: the guest network is configured from the kernel
command line, so `gateway` is required.
