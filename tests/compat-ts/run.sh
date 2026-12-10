#!/usr/bin/env bash
# Run the TypeScript SDK's own live e2e tests, unmodified, against a running
# DicerVM daemon.
#
#   SLICER_URL         daemon URL or unix socket (default http://127.0.0.1:8080)
#   SLICER_TOKEN       bearer token (or SLICER_TOKEN_FILE to read it from a file)
#   SLICER_HOST_GROUP  host group to launch VMs in (default sbox)
#   SLICER_RESTORE_E2E=1 also runs test/restore.e2e.test.ts (suspend/restore)
#
# Extra arguments are passed to vitest, e.g. ./run.sh -t 'execBuffered'.
set -euo pipefail

SDK_TS_REPO="${SDK_TS_REPO:-https://github.com/DicerVM/slicer-sdk-ts.git}"
# @slicervm/sdk v0.1.13
SDK_TS_COMMIT="${SDK_TS_COMMIT:-4b11e72c7f5edf1544fb9cc983a8fcf494dbf0b1}"

here="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
sdk="$here/.sdk-ts"

if [ ! -d "$sdk/.git" ]; then
  git clone --quiet "$SDK_TS_REPO" "$sdk"
fi
if ! git -C "$sdk" cat-file -e "$SDK_TS_COMMIT^{commit}" 2>/dev/null; then
  git -C "$sdk" fetch --quiet origin "$SDK_TS_COMMIT" || git -C "$sdk" fetch --quiet origin
fi
if [ "$(git -C "$sdk" rev-parse HEAD)" != "$SDK_TS_COMMIT" ]; then
  git -C "$sdk" checkout --quiet --detach "$SDK_TS_COMMIT"
fi
if [ -n "$(git -C "$sdk" status --porcelain --untracked-files=no)" ]; then
  echo "error: $sdk has local changes; the suite must run unmodified" >&2
  exit 1
fi

stamp="$sdk/node_modules/.dicer-compat-commit"
if [ ! -f "$stamp" ] || [ "$(cat "$stamp")" != "$SDK_TS_COMMIT" ]; then
  (cd "$sdk" && npm ci --no-audit --no-fund)
  echo "$SDK_TS_COMMIT" > "$stamp"
fi

export SLICER_URL="${SLICER_URL:-http://127.0.0.1:8080}"
export SLICER_HOST_GROUP="${SLICER_HOST_GROUP:-sbox}"
if [ -z "${SLICER_TOKEN:-}" ] && [ -n "${SLICER_TOKEN_FILE:-}" ]; then
  SLICER_TOKEN="$(tr -d '[:space:]' < "$SLICER_TOKEN_FILE")"
fi
if [ -n "${SLICER_TOKEN:-}" ]; then
  export SLICER_TOKEN
fi

tests=(test/vm.e2e.test.ts test/vm.bg.e2e.test.ts)
if [ "${SLICER_RESTORE_E2E:-}" = "1" ]; then
  export SLICER_RESTORE_E2E
  tests+=(test/restore.e2e.test.ts)
fi

cd "$sdk"
exec npx vitest run "${tests[@]}" "$@"
