# Go SDK compatibility suite

Go tests that drive a running DicerVM daemon through the unmodified Go SDK
(`github.com/slicervm/sdk` v0.0.76). They cover what the TypeScript e2e
suite skips on Linux or does not test: full-duplex exec stdin, exec users,
env, cwd and shell mode, cp-v1 placement in both directions, chunked copy,
filesystem calls and watch, tags, the interactive shell WebSocket, port
forwarding, background exec, secrets, health, logs and stats.

Every test skips unless `SLICER_URL` is set:

    SLICER_URL=http://127.0.0.1:8080 SLICER_TOKEN=... go test -v ./...

`SLICER_TOKEN_FILE` can be used instead of `SLICER_TOKEN`. VMs are created
in `SLICER_HOST_GROUP` (default `sbox`) with 1 vCPU and 1 GiB and are deleted
when the test ends. Most tests share one VM; the rest create their own.

`DICER_LIFECYCLE=1` enables the tests that change power state: pause and
resume, shutdown and relaunch, commit and fork, and suspend and restore.
They need a host group that supports persistent VMs and snapshots.

`DICER_PROXY=1` enables the egress proxy admin test. It needs `dicer proxy
up` running with the daemon's state directory, and creates and deletes its
own clients, secrets and rules.

With `DICER_RUNTIME=local`, checks that need a real guest are skipped: the
non-root default user, the secrets mount and the chunked-copy helper.

The cp tests record the SDK's requests and fail if it fell back to the
legacy copy modes. That fallback is silent in the SDK, so without the check
a daemon without cp-v1 would still pass.
