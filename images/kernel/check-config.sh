#!/bin/sh
# Verify that every option requested in a config fragment survived
# `make olddefconfig` (i.e. its dependencies were satisfied).
#
# usage: check-config.sh <fragment> <.config>
set -eu

fragment=$1
config=$2
fail=0

while IFS= read -r line; do
	case $line in
	CONFIG_*=*)
		if ! grep -qxF -- "$line" "$config"; then
			actual=$(grep -E "^(# )?${line%%=*}[= ]" "$config" || echo "<absent>")
			echo "MISSING: wanted '$line', got '$actual'" >&2
			fail=1
		fi
		;;
	"# CONFIG_"*" is not set")
		opt=${line#\# }
		opt=${opt%% *}
		if grep -qE "^${opt}=" "$config"; then
			echo "MISSING: wanted '$line', got '$(grep -E "^${opt}=" "$config")'" >&2
			fail=1
		fi
		;;
	esac
done <"$fragment"

if [ "$fail" -ne 0 ]; then
	echo "kernel config check failed" >&2
	exit 1
fi
echo "kernel config check passed ($(grep -cE '^(CONFIG_|# CONFIG_)' "$fragment") options)"
