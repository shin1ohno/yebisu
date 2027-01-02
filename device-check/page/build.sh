#!/usr/bin/env bash
# Assemble the try-it page in OUT: the page's files, the judge as WebAssembly
# and the state of every item. Needs the wasm32-unknown-unknown target.
#   device-check/page/build.sh OUT
set -euo pipefail
out=${1:?usage: build.sh OUT}
page=$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)
root=$(cd "$page/../.." && pwd)
target=${CARGO_TARGET_DIR:-$root/target/page}
mkdir -p "$out"
# Panic messages carry source paths; keep this machine's out of a public file.
remap="--remap-path-prefix=$HOME=~ --remap-path-prefix=$root=yebisu"
(cd "$page/judge" && RUSTFLAGS="$remap" CARGO_TARGET_DIR=$target python3 "$root/scripts/guarded.py" \
  cargo build --locked --release --target wasm32-unknown-unknown)
cp "$target/wasm32-unknown-unknown/release/yebisu_check_page.wasm" "$out/judge.wasm"
cp "$page"/{index.html,style.css,app.js,items.js,questions.js,ipad.js,judge.js,shell.js,hands.js} "$out/"
cp "$root/device-check/questions.json" "$out/"
python3 "$root/scripts/device_check/status.py" --page "$out/items.json"
