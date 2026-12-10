# syntax=docker/dockerfile:1
#
# DicerVM guest kernel for Firecracker.
#
# Builds a 6.1 LTS kernel from Firecracker's guest config plus our fragment
# (dicer.config) and ships it in a scratch image:
#
#   /boot/vmlinux   the kernel Firecracker boots
#                     amd64: uncompressed ELF vmlinux
#                     arm64: arch/arm64/boot/Image (what Firecracker expects
#                            on aarch64), stored under the same name so the
#                            daemon extracts one path on every architecture
#   /boot/config    the final .config
#
# Build (context = this directory):
#   docker build -t dicer-kernel:6.1-x86_64 images/kernel
#   docker buildx build --platform linux/arm64 -t dicer-kernel:6.1-aarch64 images/kernel
#
# Only check the config (fast, no compile):
#   docker build --target config images/kernel

# Latest 6.1.y longterm release; bump both together
# (sha256 from https://cdn.kernel.org/pub/linux/kernel/v6.x/sha256sums.asc).
ARG KERNEL_VERSION=6.1.194
ARG KERNEL_SHA256=d89a1bde5bb55bd15cb2a25403b71b16f34df137108280469c69323ba3ab155b

# Firecracker v1.18.0, pinned by commit; the config checksums pin the content.
ARG FIRECRACKER_COMMIT=eaf83bb718a559d324613d566eaf776b31a62340
ARG FC_CONFIG_X86_64_SHA256=153ca1b40f3312bfb40b7587b471ea548a915f98f480f0d0892a1537957a2147
ARG FC_CONFIG_AARCH64_SHA256=5c73202d00b5591ad987d9f808208a318e317fd32dbc17de613c5a93fabe2939

# ---------------------------------------------------------------------------
# Toolchain. Runs on the build host's architecture and cross-compiles when
# the target architecture differs.
FROM --platform=$BUILDPLATFORM debian:bookworm-slim AS toolchain
ARG BUILDARCH
ARG TARGETARCH
RUN set -eux; \
    case "$TARGETARCH" in amd64|arm64) ;; *) echo "unsupported TARGETARCH: $TARGETARCH" >&2; exit 1;; esac; \
    cross=""; \
    if [ "$BUILDARCH" != "$TARGETARCH" ]; then \
        case "$TARGETARCH" in \
            amd64) cross=gcc-x86-64-linux-gnu ;; \
            arm64) cross=gcc-aarch64-linux-gnu ;; \
        esac; \
    fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
        bc bison build-essential ca-certificates cpio flex kmod \
        libelf-dev libssl-dev python3 xz-utils $cross; \
    rm -rf /var/lib/apt/lists/*

# ---------------------------------------------------------------------------
# Kernel source.
FROM toolchain AS source
ARG KERNEL_VERSION
ARG KERNEL_SHA256
ADD --checksum=sha256:${KERNEL_SHA256} \
    https://cdn.kernel.org/pub/linux/kernel/v6.x/linux-${KERNEL_VERSION}.tar.xz /tmp/linux.tar.xz
RUN mkdir /src && tar -xJf /tmp/linux.tar.xz -C /src --strip-components=1 && rm /tmp/linux.tar.xz
WORKDIR /src

# ---------------------------------------------------------------------------
# Configuration: Firecracker base + dicer.config, then olddefconfig and a
# check that every option we asked for is actually enabled.
FROM source AS config
ARG BUILDARCH
ARG TARGETARCH
ARG FIRECRACKER_COMMIT
ARG FC_CONFIG_X86_64_SHA256
ARG FC_CONFIG_AARCH64_SHA256
ADD --checksum=sha256:${FC_CONFIG_X86_64_SHA256} \
    https://raw.githubusercontent.com/firecracker-microvm/firecracker/${FIRECRACKER_COMMIT}/resources/guest_configs/microvm-kernel-ci-x86_64-6.1.config \
    /fc/x86_64.config
ADD --checksum=sha256:${FC_CONFIG_AARCH64_SHA256} \
    https://raw.githubusercontent.com/firecracker-microvm/firecracker/${FIRECRACKER_COMMIT}/resources/guest_configs/microvm-kernel-ci-aarch64-6.1.config \
    /fc/arm64.config
COPY dicer.config check-config.sh /fc/
# Shared by this and the next stage: ARCH, CROSS_COMPILE and the image target.
RUN set -eux; \
    case "$TARGETARCH" in \
        amd64) arch=x86_64; base=/fc/x86_64.config; target=vmlinux; out=vmlinux; cc=x86_64-linux-gnu- ;; \
        arm64) arch=arm64;  base=/fc/arm64.config;  target=Image;   out=arch/arm64/boot/Image; cc=aarch64-linux-gnu- ;; \
    esac; \
    [ "$BUILDARCH" = "$TARGETARCH" ] && cc=""; \
    printf 'ARCH=%s\nCROSS_COMPILE=%s\nTARGET=%s\nOUT=%s\n' "$arch" "$cc" "$target" "$out" > /fc/build.env; \
    cat /fc/build.env; \
    export ARCH="$arch" CROSS_COMPILE="$cc"; \
    KCONFIG_CONFIG=.config ./scripts/kconfig/merge_config.sh -m "$base" /fc/dicer.config; \
    make olddefconfig; \
    sh /fc/check-config.sh /fc/dicer.config .config

# ---------------------------------------------------------------------------
# Compile.
FROM config AS build
RUN set -eux; \
    . /fc/build.env; \
    export ARCH CROSS_COMPILE; \
    make -j"$(nproc)" "$TARGET"; \
    mkdir -p /out/boot; \
    cp "$OUT" /out/boot/vmlinux; \
    cp .config /out/boot/config; \
    ls -l /out/boot

# ---------------------------------------------------------------------------
# Result: just the kernel and its config.
FROM scratch AS kernel
ARG KERNEL_VERSION
LABEL org.opencontainers.image.title="dicer-kernel" \
      org.opencontainers.image.description="Firecracker guest kernel for DicerVM (/boot/vmlinux)" \
      org.opencontainers.image.version="${KERNEL_VERSION}" \
      org.opencontainers.image.licenses="GPL-2.0-only" \
      org.opencontainers.image.source="https://github.com/DicerVM/dicervm"
COPY --from=build /out/ /
