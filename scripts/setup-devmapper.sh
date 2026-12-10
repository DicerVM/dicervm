#!/usr/bin/env bash
# Create a loop-backed devmapper thin pool for DicerVM root disks and
# configure containerd's devmapper snapshotter to use it.
#
# Ported from flintlock's `flintlock-provision devpool` (see its provisioning
# guide). A loop-backed pool is meant for development and single hosts; for
# production put the pool on a real block device (direct-lvm).
#
# Usage (as root):
#   scripts/setup-devmapper.sh             # create the pool, print the config
#   scripts/setup-devmapper.sh --install   # ... and add it to containerd's config
#   scripts/setup-devmapper.sh --install --restart   # ... and restart containerd
#   scripts/setup-devmapper.sh --service   # ... and recreate the pool at boot
#
# Environment:
#   DICER_POOL_NAME        thin pool name                (dicer-thinpool)
#   DICER_DEVMAPPER_DIR    where the backing files live  (/var/lib/dicer/devmapper)
#   DICER_POOL_DATA_SIZE   sparse data file size         (100G)
#   DICER_POOL_META_SIZE   sparse metadata file size     (2G)
#   DICER_BASE_IMAGE_SIZE  size of each thin device      (10GB)
#   CONTAINERD_CONFIG      containerd config file        (/etc/containerd/config.toml)
#
# Running it again is safe: existing files, loop devices, the pool and the
# containerd config section are reused, not recreated.

set -euo pipefail

POOL_NAME="${DICER_POOL_NAME:-dicer-thinpool}"
DIR="${DICER_DEVMAPPER_DIR:-/var/lib/dicer/devmapper}"
DATA_SIZE="${DICER_POOL_DATA_SIZE:-100G}"
META_SIZE="${DICER_POOL_META_SIZE:-2G}"
BASE_IMAGE_SIZE="${DICER_BASE_IMAGE_SIZE:-10GB}"
CONTAINERD_CONFIG="${CONTAINERD_CONFIG:-/etc/containerd/config.toml}"

DATA_FILE="$DIR/data"
META_FILE="$DIR/metadata"
SNAPSHOTTER_ROOT="$DIR/snapshotter"

# Thin pool table parameters, as flintlock: 64 KiB data blocks (128 sectors)
# and a low water mark of 32768 blocks.
SECTOR_SIZE=512
DATA_BLOCK_SIZE=128
LOW_WATER_MARK=32768

INSTALL=0
RESTART=0
SERVICE=0

usage() {
	sed -n '2,/^$/{s/^# \{0,1\}//;p}' "$0"
}

for arg in "$@"; do
	case "$arg" in
	--install) INSTALL=1 ;;
	--restart) RESTART=1 ;;
	--service) SERVICE=1 ;;
	-h | --help)
		usage
		exit 0
		;;
	*)
		echo "unknown argument: $arg" >&2
		usage >&2
		exit 2
		;;
	esac
done

log() { echo "==> $*" >&2; }
die() {
	echo "error: $*" >&2
	exit 1
}

[[ $EUID -eq 0 ]] || die "must run as root"
for tool in losetup dmsetup blockdev truncate; do
	command -v "$tool" >/dev/null || die "$tool not found (install util-linux and lvm2/device-mapper)"
done

# create_sparse_file PATH SIZE: create PATH as a sparse file unless it exists.
create_sparse_file() {
	local path="$1" size="$2"
	if [[ -e $path ]]; then
		log "reusing $path ($(du -h --apparent-size "$path" | cut -f1) apparent)"
	else
		log "creating sparse file $path ($size)"
		truncate -s "$size" "$path"
	fi
}

# associate_loop_device PATH: print the loop device backing PATH, creating
# one if needed.
associate_loop_device() {
	local path="$1" dev
	dev="$(losetup --output NAME --noheadings --associated "$path" | head -n1 | tr -d '[:space:]')"
	if [[ -z $dev ]]; then
		dev="$(losetup --find --show "$path")"
		log "attached $path to $dev"
	else
		log "$path is already attached to $dev"
	fi
	echo "$dev"
}

create_pool() {
	mkdir -p "$DIR" "$SNAPSHOTTER_ROOT"
	chmod 0700 "$DIR"

	create_sparse_file "$DATA_FILE" "$DATA_SIZE"
	create_sparse_file "$META_FILE" "$META_SIZE"

	local datadev metadev
	datadev="$(associate_loop_device "$DATA_FILE")"
	metadev="$(associate_loop_device "$META_FILE")"

	if dmsetup info "$POOL_NAME" >/dev/null 2>&1; then
		log "thin pool $POOL_NAME already exists"
		dmsetup status "$POOL_NAME" >&2
		return
	fi

	local data_bytes length_sectors table
	data_bytes="$(blockdev --getsize64 "$datadev")"
	length_sectors=$((data_bytes / SECTOR_SIZE))
	table="0 $length_sectors thin-pool $metadev $datadev $DATA_BLOCK_SIZE $LOW_WATER_MARK 1 skip_block_zeroing"

	# A brand-new metadata device must start zeroed; a sparse file does. When
	# the files are reused (after a reboot) the existing metadata, and with it
	# every thin device, is kept.
	log "creating thin pool $POOL_NAME: $table"
	dmsetup create "$POOL_NAME" --table "$table"
}

# containerd's Transfer service only unpacks into snapshotters listed in its
# unpack_config. Setting the list replaces the default (overlayfs only), so
# both are listed.
platform_string() {
	case "$(uname -m)" in
	x86_64) echo linux/amd64 ;;
	aarch64) echo linux/arm64 ;;
	*) echo "linux/$(uname -m)" ;;
	esac
}

config_snippet() {
	local platform
	platform=$(platform_string)
	cat <<EOF
[plugins."io.containerd.snapshotter.v1.devmapper"]
  pool_name = "$POOL_NAME"
  root_path = "$SNAPSHOTTER_ROOT"
  base_image_size = "$BASE_IMAGE_SIZE"
  fs_type = "ext4"
  discard_blocks = true

[[plugins."io.containerd.transfer.v1.local".unpack_config]]
  platform = "$platform"
  snapshotter = "overlayfs"
  differ = "walking"

[[plugins."io.containerd.transfer.v1.local".unpack_config]]
  platform = "$platform"
  snapshotter = "devmapper"
  differ = "walking"
EOF
}

install_config() {
	if [[ -f $CONTAINERD_CONFIG ]] && grep -q 'io\.containerd\.snapshotter\.v1\.devmapper' "$CONTAINERD_CONFIG"; then
		if grep -q "pool_name *= *\"$POOL_NAME\"" "$CONTAINERD_CONFIG"; then
			log "$CONTAINERD_CONFIG already configures the devmapper snapshotter with $POOL_NAME"
		else
			log "WARNING: $CONTAINERD_CONFIG already has a devmapper section with another pool; not touching it"
			log "set it to the snippet printed above by hand"
		fi
		return
	fi

	mkdir -p "$(dirname "$CONTAINERD_CONFIG")"
	if [[ ! -s $CONTAINERD_CONFIG ]]; then
		log "writing $CONTAINERD_CONFIG"
		{
			echo "version = 3"
			echo
			config_snippet
		} >"$CONTAINERD_CONFIG"
	else
		if ! grep -Eq '^version *= *[23]' "$CONTAINERD_CONFIG"; then
			log "WARNING: $CONTAINERD_CONFIG has no 'version = 3' (or 2); containerd 2.x may treat it as version 1"
		fi
		cp -a "$CONTAINERD_CONFIG" "$CONTAINERD_CONFIG.bak.$(date +%Y%m%d%H%M%S)"
		log "appending the devmapper section to $CONTAINERD_CONFIG (backup saved next to it)"
		{
			echo
			config_snippet
		} >>"$CONTAINERD_CONFIG"
	fi
}

# Loop devices and dm tables do not survive a reboot. This unit recreates
# them (reusing the backing files) before containerd starts.
install_service() {
	local script unit=/etc/systemd/system/dicer-thinpool.service
	script="$(readlink -f "$0")"
	install -D -m 0755 "$script" /usr/local/sbin/dicer-setup-devmapper
	log "writing $unit"
	cat >"$unit" <<EOF
[Unit]
Description=DicerVM devmapper thin pool ($POOL_NAME)
DefaultDependencies=no
After=local-fs.target
Before=containerd.service
RequiresMountsFor=$DIR

[Service]
Type=oneshot
RemainAfterExit=yes
Environment=DICER_POOL_NAME=$POOL_NAME
Environment=DICER_DEVMAPPER_DIR=$DIR
Environment=DICER_POOL_DATA_SIZE=$DATA_SIZE
Environment=DICER_POOL_META_SIZE=$META_SIZE
ExecStart=/usr/local/sbin/dicer-setup-devmapper

[Install]
WantedBy=multi-user.target
RequiredBy=containerd.service
EOF
	systemctl daemon-reload
	systemctl enable dicer-thinpool.service
}

create_pool

echo
echo "# containerd config (version 3) for the devmapper snapshotter:"
config_snippet
echo

if ((INSTALL)); then
	install_config
fi

if ((SERVICE)); then
	install_service
fi

if ((RESTART)); then
	log "restarting containerd"
	systemctl restart containerd
	if command -v ctr >/dev/null; then
		ctr plugins ls | grep -E 'devmapper' >&2 || true
	fi
elif ((INSTALL)); then
	log "restart containerd to load the config: systemctl restart containerd"
fi

log "check the snapshotter with: ctr plugins ls | grep devmapper   (STATUS should be ok)"
