#!/usr/bin/env bash
# Assembles the complete typing page, ready to publish or to serve:
#   tools/typing-lab/page/build.sh WORK_DIR
# leaves the page in WORK_DIR/site. Downloads and builds stay in WORK_DIR.
# CARGO names the cargo command. A part that is there is kept, unless
#   REBUILD_TERM=1  compile the terminal core and the engine again
#   REBUILD_VM=1    build the small Linux again (root for its chroot; a minute)
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mkdir -p "${1:?usage: build.sh WORK_DIR}" && cd "$1" && pwd)"
site="$work/site"
v86_version=0.5.494

mkdir -p "$work/npm" "$site"/{vendor,vm,term}
if [[ ! -f "$work/npm/node_modules/v86/build/v86.wasm" ]]; then
  (cd "$work/npm" && npm install --no-audit --no-fund --no-save "v86@$v86_version")
fi
v86="$work/npm/node_modules/v86"

if [[ ! -s "$site/term/term_bg.wasm" || "${REBUILD_TERM:-0}" == 1 ]]; then
  "$here/build-wasm.sh" "$work" "$site/term"
  # The engine's commit, for the page's own text; + marks changes beyond it.
  engine="$(git -C "$here" log -1 --format=%h -- ../../../crates/yebisu-predict)"
  [[ -z "$(git -C "$here" status --porcelain -- ../../../crates/yebisu-predict)" ]] || engine="$engine+"
  printf '%s' "$engine" > "$work/engine"
fi
if [[ ! -s "$site/vm/state.bin" || "${REBUILD_VM:-0}" == 1 ]]; then
  "$here/vm/build-vm.sh" "$work/vm" "$v86/build" "$site/vm/state.bin"
fi
cp "$v86/build/libv86.js" "$v86/build/v86.wasm" "$site/vendor/"

rm -rf "${site:?}"/{js,css,data,sessions}
cp -r "$here"/{index.html,js,css,data,sessions} "$site/"
size() { stat -c %s "$1"; }
cat > "$site/manifest.json" <<JSON
{
  "script": "vendor/libv86.js",
  "v86": { "path": "vendor/v86.wasm", "size": $(size "$site/vendor/v86.wasm") },
  "state": { "path": "vm/state.bin", "size": $(size "$site/vm/state.bin") },
  "memory": $((96 << 20)),
  "engine": "$(cat "$work/engine")"
}
JSON
python3 -I "$here/licenses.py" "$here/wasm" "$work/alacritty_terminal-0.26.0" "$v86" "$work/vm/packages.txt" > "$site/LICENSES.txt"
(cd "$site" && find . -type f -printf '%10s  %P\n' | sort -k2 && du -sh .)
