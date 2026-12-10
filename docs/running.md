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
