#!/usr/bin/env bash
# Regenerate vendor/fc-api/src/codegen.rs from vendor/fc-api/spec/firecracker.yaml.
# Builds the upstream fc-api crate, whose build script converts the Swagger
# spec with `npx swagger2openapi` and generates the client with progenitor,
# and copies its output. Needs Node.js (npx) and network access; normal
# builds need neither.
set -euo pipefail
root=$(cd "$(dirname "$0")/.." && pwd)
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

cargo new -q --lib "$work/regen"
cd "$work/regen"
echo 'fc-api = "=0.2.3"' >> Cargo.toml
cargo fetch -q
src=$(dirname "$(cargo metadata --format-version 1 | python3 -c 'import json,sys; print(next(p["manifest_path"] for p in json.load(sys.stdin)["packages"] if p["name"]=="fc-api"))')")
# Build against our spec, not the one in the published crate.
cp "$root/vendor/fc-api/spec/firecracker.yaml" "$work/firecracker.yaml"
cp -r "$src" "$work/fc-api"
cp "$work/firecracker.yaml" "$work/fc-api/spec/firecracker.yaml"
sed -i 's|^fc-api = .*|fc-api = { path = "../fc-api" }|' Cargo.toml
cargo build -q
out=$(dirname "$(find target/debug/build -name codegen.rs -path '*fc-api*' | head -1)")
cp "$out/codegen.rs" "$root/vendor/fc-api/src/codegen.rs"
cp "$out/firecracker-openapi3.json" "$root/vendor/fc-api/spec/firecracker-openapi3.json"
echo "updated vendor/fc-api/src/codegen.rs"
