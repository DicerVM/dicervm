# DicerVM

An open-source microVM manager that is wire-compatible with the
[SlicerVM](https://slicervm.com) REST API. The unmodified SlicerVM SDKs
([Go](https://github.com/slicervm/sdk), [TypeScript](https://github.com/slicervm/sdk-ts))
and the [Slicer MCP server](https://github.com/slicervm/mcp) work against it.

DicerVM is written in Rust. It runs Firecracker microVMs from OCI images stored
in containerd's devmapper snapshotter. Its design borrows from
[flintlock](https://github.com/liquidmetal-dev/flintlock).

> **Status:** early development. See [`docs/api-contract.md`](docs/api-contract.md)
> for the API being implemented.

## Layout

| Crate | Purpose |
|---|---|
| `crates/dicer-types` | Wire types that match the SlicerVM SDKs field for field |
| `crates/dicer-agent` | Guest agent (vsock HTTP server): exec, cp, fs, shell, forward |
| `crates/dicer-vmm` | Hypervisor abstraction and Firecracker backend |
| `crates/dicer-image` | containerd image pull and devmapper root disks |
| `crates/dicer-net` | Bridge, TAP, IPAM and NAT |
| `crates/dicerd` | The `dicer` daemon and REST API |

## License

[MPL-2.0](LICENSE)
