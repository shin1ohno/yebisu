#!/usr/bin/env bash
# Builds the try-it page: scripts/bell/page.sh OUT
# The engine is the host program's own decision code as WebAssembly.
set -euo pipefail
root=$(cd "$(dirname "$0")/../.." && pwd)
out=${1:?usage: page.sh OUT}
target=wasm32-unknown-unknown
cd "$root"
cargo build --locked --release --package yebisu-bell-web --target "$target" \
    --config 'profile.release.opt-level=3' --config 'profile.release.lto=true' \
    --config 'profile.release.codegen-units=1' --config 'profile.release.panic="abort"' \
    --config 'profile.release.strip=true'
mkdir -p "$out"
cp -R crates/yebisu-bell-web/page/. "$out/"
cp "${CARGO_TARGET_DIR:-target}/$target/release/yebisu_bell_web.wasm" "$out/bell.wasm"
