# Guest images

Two OCI images are used by DicerVM:

- dicer-kernel: a Linux 6.1 kernel built from Firecracker's guest config plus
  kernel/dicer.config. It contains /boot/vmlinux and /boot/config.
- dicer-systemd: an Ubuntu 24.04 root filesystem with systemd, the dicer-agent
  service and the kernel from dicer-kernel at /boot/vmlinux.

DicerVM unpacks dicer-systemd into a devmapper snapshot, uses it as /dev/vda,
and boots the kernel found at /boot/vmlinux in the same image.

The guest network is configured by the kernel ip= argument. Hostname, DNS,
SSH keys, secrets and userdata are applied by dicer-agent at boot. The default
user is ubuntu (uid 1000, passwordless sudo, no password). The root account
is locked.

Build locally:

```sh
docker build -t dicer-kernel:6.1-x86_64 images/kernel
docker build -f images/dicer-systemd/Dockerfile \
  --build-arg KERNEL_IMAGE=dicer-kernel:6.1-x86_64 \
  -t dicer-systemd:6.1-x86_64-latest .
```

The rootfs build uses the repository root as context because it compiles
dicer-agent. `docker build --target config images/kernel` checks the kernel
configuration without compiling.

CI publishes ghcr.io/dicervm/dicer-kernel:6.1-<arch> and
ghcr.io/dicervm/dicer-systemd:6.1-<arch>-latest from the main branch.
