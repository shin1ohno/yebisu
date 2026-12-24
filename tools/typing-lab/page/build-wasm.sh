#!/usr/bin/env bash
# Compiles the app's terminal core and the predicted echo engine for the page.
#   build-wasm.sh WORK_DIR OUT_DIR
# CARGO names the cargo command (a guarded one on a shared host).
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
work="$1"
out="$2"
read -r -a cargo <<<"${CARGO:-cargo}"
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$work/target}"

core=alacritty_terminal-0.26.0
core_sha=bda177466b9524d59f1b12f0dd30b68696788e9992a7e959021c4a0ed96fcf59
bindgen=wasm-bindgen-0.2.128-x86_64-unknown-linux-musl

mkdir -p "$work/dl" "$out"
fetch() { [[ -s "$2" ]] || curl -fsSL --retry 3 -o "$2" "$1"; }
fetch "https://static.crates.io/crates/alacritty_terminal/$core.crate" "$work/dl/$core.crate"
echo "$core_sha  $work/dl/$core.crate" | sha256sum --check --quiet
fetch "https://github.com/wasm-bindgen/wasm-bindgen/releases/download/0.2.128/$bindgen.tar.gz" \
  "$work/dl/$bindgen.tar.gz"
tar -xzf "$work/dl/$bindgen.tar.gz" -C "$work"

# The same grid, parser and modes as the app; only its process and pty half
# goes, which no browser has. The copy stays outside the repository.
rm -rf "${work:?}/$core"
tar -xzf "$work/dl/$core.crate" -C "$work"
rm -rf "${work:?}/$core"/{Cargo.toml.orig,Cargo.lock,tests,src/tty,src/event_loop.rs}
sed -i -E '/^pub mod (event_loop|tty);$/d' "$work/$core/src/lib.rs"
python3 -I - "$work/$core/Cargo.toml" <<'PY'
import re
import sys

path = sys.argv[1]
text = open(path, encoding="utf-8").read()
gone = r"dependencies\.(?:home|libc|polling)|dev-dependencies\.serde_json|target\.[^\n]*|\[test\]"
text = re.sub(rf"(?ms)^\[(?:{gone})\]\n.*?(?=^\[|\Z)", "", text)
open(path, "w", encoding="utf-8").write(text)
PY

cd "$here/wasm"
"${cargo[@]}" --config "patch.crates-io.alacritty_terminal.path='$work/$core'" \
  build --release --target wasm32-unknown-unknown
"$work/$bindgen/wasm-bindgen" --target web --no-typescript --out-dir "$out" --out-name term \
  "$CARGO_TARGET_DIR/wasm32-unknown-unknown/release/yebisu_typing_page.wasm"
ls -l "$out"
