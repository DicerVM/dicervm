# TypeScript SDK compatibility suite

This runs the live e2e tests that ship with the TypeScript SDK
(`@slicervm/sdk`) against a running DicerVM daemon. The tests are not
modified. `run.sh` clones github.com/DicerVM/slicer-sdk-ts at the commit
pinned in `SDK_TS_COMMIT` (v0.1.13) into `.sdk-ts`, runs `npm ci`, and then
runs vitest on `test/vm.e2e.test.ts` and `test/vm.bg.e2e.test.ts`.

    SLICER_URL=http://127.0.0.1:8080 SLICER_TOKEN=... ./run.sh

`SLICER_URL` defaults to `http://127.0.0.1:8080` and `SLICER_HOST_GROUP` to
`sbox`. The token can also be read from a file with `SLICER_TOKEN_FILE`.
Set `SLICER_RESTORE_E2E=1` to add `test/restore.e2e.test.ts`, which suspends
and restores a persistent VM. Extra arguments go to vitest, so
`./run.sh -t execBuffered` runs a subset.

Each test creates its own 1 vCPU, 1 GiB VM in the host group, so the group
needs room for a few VMs at once. Requires git, Node 18 or newer and npm.

The suite skips streaming stdin and suspend/restore when the daemon reports
`platform: linux`. The Go suite in `../compat-go` covers those.
