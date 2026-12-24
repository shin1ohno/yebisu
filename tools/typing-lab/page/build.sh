#!/usr/bin/env bash
# Assembles the complete typing page, ready to publish or to serve:
#   tools/typing-lab/page/build.sh WORK_DIR
# leaves the page in WORK_DIR/site. The whole page is put together beside it
# and takes its place only at the end, so a step that fails leaves the old one
# as it was. Downloads and builds stay in WORK_DIR.
#
# CARGO names the cargo command. A part that is there is kept, unless
#   REBUILD_TERM=1  compile the terminal core and the engine again
#   REBUILD_VM=1    build the small Linux again (root for its chroot; a minute)
#   REFRESH_LOCK=1  with REBUILD_TERM=1: let cargo renew wasm/Cargo.lock, which
#                   is needed when the engine's own dependencies changed
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$(mkdir -p "${1:?usage: build.sh WORK_DIR}" && cd "$1" && pwd)"
parts="$work/parts"
v86_version=0.5.494

fresh="$(mktemp -d "$work/site.new.XXXXXX")"
trap 'rm -rf "${fresh:?}"' EXIT
mkdir -p "$parts" "$work/npm" "$fresh"/{vendor,vm}
chmod 755 "$fresh"

# swap NEW PLACE: NEW takes the place of a directory in one step each way.
swap() {
  local new="$1" place="$2"
  if [[ -e "$place" ]]; then
    rm -rf "${place:?}.old"
    mv "$place" "$place.old"
  fi
  mv "$new" "$place"
  rm -rf "${place:?}.old"
}

if [[ ! -f "$work/npm/node_modules/v86/build/v86.wasm" ]]; then
  (cd "$work/npm" && npm install --no-audit --no-fund --no-save "v86@$v86_version")
fi
v86="$work/npm/node_modules/v86"

if [[ ! -s "$parts/term/term_bg.wasm" || "${REBUILD_TERM:-0}" == 1 ]]; then
  rm -rf "${parts:?}/term.new"
  "$here/build-wasm.sh" "$work" "$parts/term.new"
  swap "$parts/term.new" "$parts/term"
fi
if [[ ! -s "$parts/vm/state.bin" || "${REBUILD_VM:-0}" == 1 ]]; then
  rm -rf "${parts:?}/vm.new"
  mkdir -p "$parts/vm.new"
  "$here/vm/build-vm.sh" "$work/vm" "$v86/build" "$parts/vm.new/state.bin"
  cp "$work/vm/packages.txt" "$parts/vm.new/"
  swap "$parts/vm.new" "$parts/vm"
fi

cp -r "$here"/{index.html,js,css,data,sessions} "$fresh/"
mkdir "$fresh/term"
cp "$parts"/term/{term.js,term_bg.wasm} "$fresh/term/"
cp "$parts/vm/state.bin" "$fresh/vm/"
cp "$v86"/build/{libv86.js,v86.wasm} "$fresh/vendor/"
size() { stat -c %s "$fresh/$1"; }
cat > "$fresh/manifest.json" <<JSON
{
  "script": "vendor/libv86.js",
  "v86": { "path": "vendor/v86.wasm", "size": $(size vendor/v86.wasm) },
  "state": { "path": "vm/state.bin", "size": $(size vm/state.bin) },
  "memory": $((96 << 20)),
  "engine": "$(cat "$parts/term/engine")"
}
JSON
python3 -I "$here/licenses.py" "$parts/term/crates.txt" "$v86" "$parts/vm/packages.txt" > "$fresh/LICENSES.txt"
python3 -I "$here/check-site.py" "$fresh"

swap "$fresh" "$work/site"
(cd "$work/site" && find . -type f -printf '%10s  %P\n' | sort -k2 && du -sh .)
engine="$(cat "$parts/term/engine")"
now="$(git -C "$here" log -1 --format=%h -- ../../../crates/yebisu-predict)"
echo "engine in the page: $engine"
if [[ "${engine%+}" != "$now" ]]; then
  echo "note: the engine of this tree is $now; REBUILD_TERM=1 takes it in"
fi
