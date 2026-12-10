# DicerVM proxy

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
      ca:
        generate: true
      network:
        mode: isolated
        drop: ["0.0.0.0/0"]
        allow: ["192.168.222.1:3128", "192.168.222.1:3129"]
```

The guest has to trust the proxy's certificate: the helper verifies the
proxy's TLS port against the guest trust store, which holds the group's CA
(`ca: generate: true`) after boot, plus /runner/ca.crt.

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

### Differences from SlicerVM

- All outbound TCP is redirected, not only ports 80 and 443, so connections
  to other ports also go through the proxy as `CONNECT host:port`.
- Only IPv4 is redirected; DicerVM guests have no IPv6 route.
- The DNS stub is on by default; `--dns=false` turns it off.
- `HTTP(S)_PROXY`, apt and Docker get the plain HTTP port with the token, not
  the TLS port, as some clients do not support HTTPS proxies.
