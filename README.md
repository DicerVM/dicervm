# DicerVM

DicerVM manages Firecracker microVMs on Linux. Its HTTP API follows the
SlicerVM API, so the SlicerVM Go and TypeScript SDKs can be used as clients.
VM root filesystems are OCI images, stored with containerd's devmapper
snapshotter.

This is early work. The API being implemented is described in
docs/api-contract.md. The `dicer` binary is both the daemon (`dicer up`) and a
command-line client with the same commands as SlicerVM's `slicer` CLI; see
docs/cli.md.

Crates:

- dicer-types: request and response types
- dicer-agent: the agent that runs inside each VM (exec, file copy, shell, port forwarding)
- dicer-image: image pulls and root disks through containerd
- dicer-net: bridges, TAP devices, IP allocation and NAT
- dicer-vmm: Firecracker process management
- dicer-proxy: egress proxy with per-VM allow rules and credential
  injection (docs/proxy.md)
- dicerd: the daemon and HTTP API

Build with `cargo build --release`. Running VMs requires root, /dev/kvm,
containerd with a devmapper thin pool (scripts/setup-devmapper.sh), and a
firecracker binary.

Licensed under MPL-2.0.
