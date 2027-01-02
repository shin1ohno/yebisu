#!/bin/sh
# Usage: install_clis.sh DIR PKG VERSION...   Installs each CLI version from npm into its own folder.
dir=$1; pkg=$2; shift 2
case $pkg in *claude-code) short=claude;; *codex) short=codex;; *) echo "unknown package $pkg" >&2; exit 2;; esac
for v in "$@"; do
  d=$dir/$short-$v
  [ -f "$d/.ok" ] && continue
  mkdir -p "$d" && printf '{"private":true}\n' > "$d/package.json"
  if npm install --prefix "$d" --no-audit --no-fund --loglevel=error "$pkg@$v" > "$d/npm.log" 2>&1; then
    touch "$d/.ok"; echo "ok $short-$v"
  else echo "FAILED $short-$v: $(tail -1 "$d/npm.log")"; fi
done
