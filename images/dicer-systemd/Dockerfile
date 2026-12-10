# syntax=docker/dockerfile:1
#
# dicer-systemd: Ubuntu 24.04 microVM root filesystem for DicerVM.
#
# The image's filesystem *is* the VM's root disk (systemd is PID 1) and it
# also carries the guest kernel at /boot/vmlinux, copied from the
# dicer-kernel image.
#
# Build from the repository root (the agent is compiled from this workspace):
#
#   docker build -f images/dicer-systemd/Dockerfile \
#     --build-arg KERNEL_IMAGE=dicer-kernel:6.1-x86_64 \
#     -t dicer-systemd:6.1-x86_64-latest .
#
# The kernel can also be supplied as a named build context, which overrides
# the `kernel` stage (used by CI to pass a kernel that was never pushed):
#
#   docker buildx build -f images/dicer-systemd/Dockerfile \
#     --build-context kernel=docker-image://dicer-kernel:6.1-x86_64 .

ARG KERNEL_IMAGE=ghcr.io/dicervm/dicer-kernel:6.1-x86_64
ARG RUST_IMAGE=rust:1.100-slim-trixie
ARG UBUNTU_IMAGE=ubuntu:24.04

FROM ${KERNEL_IMAGE} AS kernel

# ---------------------------------------------------------------------------
# Guest agent: static musl binary, cross-compiled on the build host.
FROM --platform=$BUILDPLATFORM ${RUST_IMAGE} AS agent
ARG BUILDARCH
ARG TARGETARCH
# Set to "" to build against a Cargo.lock that is not up to date.
ARG CARGO_FLAGS=--locked
RUN set -eux; \
    case "$TARGETARCH" in \
        amd64) rust_target=x86_64-unknown-linux-musl ;; \
        arm64) rust_target=aarch64-unknown-linux-musl ;; \
        *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    echo "$rust_target" > /rust-target; \
    pkgs=musl-tools; \
    if [ "$BUILDARCH" != "$TARGETARCH" ]; then \
        case "$TARGETARCH" in \
            amd64) pkgs=gcc-x86-64-linux-gnu ;; \
            arm64) pkgs=gcc-aarch64-linux-gnu ;; \
        esac; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends $pkgs; \
    rm -rf /var/lib/apt/lists/*; \
    rustup target add "$rust_target"
# Cross linkers (only used when BUILDARCH != TARGETARCH).
ENV CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER=aarch64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_musl=aarch64-linux-gnu-gcc \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER=x86_64-linux-gnu-gcc \
    CC_x86_64_unknown_linux_musl=x86_64-linux-gnu-gcc
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY vendor ./vendor
RUN --mount=type=cache,target=/usr/local/cargo/registry,id=dicer-cargo-registry \
    --mount=type=cache,target=/build/target,id=dicer-agent-target-${TARGETARCH} \
    set -eux; \
    rust_target=$(cat /rust-target); \
    if [ "$BUILDARCH" = "$TARGETARCH" ]; then \
        unset CARGO_TARGET_AARCH64_UNKNOWN_LINUX_MUSL_LINKER CC_aarch64_unknown_linux_musl \
              CARGO_TARGET_X86_64_UNKNOWN_LINUX_MUSL_LINKER CC_x86_64_unknown_linux_musl; \
    fi; \
    cargo build $CARGO_FLAGS --release -p dicer-agent --target "$rust_target"; \
    install -D -m 0755 "target/$rust_target/release/dicer-agent" /out/dicer-agent

# ---------------------------------------------------------------------------
# Root filesystem.
FROM ${UBUNTU_IMAGE} AS rootfs
ENV DEBIAN_FRONTEND=noninteractive
RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        systemd systemd-sysv udev dbus libnss-myhostname \
        iproute2 iptables iputils-ping netbase ca-certificates \
        openssh-server sudo curl less nano procps python3; \
    apt-get clean; \
    rm -rf /var/lib/apt/lists/* /var/cache/debconf/*-old /var/log/apt/* /var/log/dpkg.log

COPY images/dicer-systemd/rootfs/ /

RUN set -eux; \
    # Undo the docker base image's "don't start services" shims, otherwise
    # packages installed inside the VM (e.g. docker.io) won't start.
    rm -f /usr/sbin/policy-rc.d /sbin/initctl; \
    dpkg-divert --local --rename --remove /sbin/initctl || true; \
    rm -f /etc/update-motd.d/60-unminimize; \
    \
    # Users: root locked, `ubuntu` (uid 1000) with a locked password and
    # passwordless sudo. Log in with SSH keys or through the agent.
    id ubuntu >/dev/null 2>&1 || useradd -m -u 1000 -U -s /bin/bash ubuntu; \
    [ "$(id -u ubuntu)" = 1000 ]; \
    usermod -aG sudo,adm ubuntu; \
    passwd -l root; \
    passwd -l ubuntu; \
    chmod 0440 /etc/sudoers.d/90-dicer-ubuntu; \
    visudo -c; \
    chmod 0755 /usr/local/libexec/dicer/resolv-from-pnp; \
    \
    # Per-VM identity is created on first boot.
    rm -f /etc/ssh/ssh_host_*; \
    : > /etc/machine-id; \
    rm -f /var/lib/dbus/machine-id; \
    ln -s /etc/machine-id /var/lib/dbus/machine-id; \
    \
    # Units.
    systemctl enable dicer-agent.service dicer-resolv.service \
        dicer-ssh-host-keys.service serial-getty@ttyS0.service; \
    # Networking is configured by the kernel (ip=); nothing in userspace
    # should manage or wait for it. No VT console, no periodic maintenance.
    systemctl mask \
        systemd-networkd.service systemd-networkd.socket \
        systemd-networkd-wait-online.service \
        systemd-firstboot.service \
        getty@tty1.service \
        apt-daily.timer apt-daily-upgrade.timer dpkg-db-backup.timer \
        motd-news.timer e2scrub_all.timer e2scrub_reap.service fstrim.timer

COPY --from=agent /out/dicer-agent /usr/local/bin/dicer-agent
# The SlicerVM Go SDK runs /usr/local/bin/slicer-agent for chunked copies.
RUN ln -s dicer-agent /usr/local/bin/slicer-agent

COPY --from=kernel /boot/vmlinux /boot/vmlinux
COPY --from=kernel /boot/config /boot/config

LABEL org.opencontainers.image.title="dicer-systemd" \
      org.opencontainers.image.description="Ubuntu 24.04 systemd root filesystem and kernel for DicerVM microVMs" \
      org.opencontainers.image.licenses="MPL-2.0" \
      org.opencontainers.image.source="https://github.com/DicerVM/dicervm"

# Irrelevant when booted as a VM; makes `docker run -it` drop into a shell.
CMD ["/bin/bash"]
