# Running DicerVM

DicerVM needs root, /dev/kvm, containerd 2.x with a devmapper thin pool, and
a firecracker binary (v1.10 or newer) in PATH or passed with --firecracker.

Set up the thin pool and the containerd config once:

```sh
sudo scripts/setup-devmapper.sh --install --restart
```

Building needs protoc (for the containerd gRPC bindings) and Node.js with
npx (the firecracker crate converts the Firecracker API spec at build time).

Build and start the daemon with the example config, which defines one host
group called sbox using the dicer-systemd image:

```sh
cargo build --release -p dicerd
sudo ./target/release/dicer up examples/dicer.yaml
```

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
