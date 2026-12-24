#!/usr/bin/env bash
# Installs the extra Claude Code and Codex versions outside the repository.
#   fetch.sh                     the versions in manifest.json
#   fetch.sh claude 2.1.330      one version
# They land in $LAB_PROGS (default /tmp/typing-lab-progs).
set -euo pipefail
progs=${LAB_PROGS:-/tmp/typing-lab-progs}

install() {
  local dir=$progs/$1/$2 package=@anthropic-ai/claude-code
  if [ "$1" = codex ]; then
    dir=$progs/codex-$2 package=@openai/codex
    if [ "$2" = 0.180.0 ]; then dir=$progs/codex; fi
  fi
  if [ -x "$dir/node_modules/.bin/$1" ]; then
    echo "have $1 $2"
    return
  fi
  mkdir -p "$dir"
  (cd "$dir" && npm init -y >/dev/null && npm install --no-audit --no-fund --loglevel=error "$package@$2")
}

if [ $# -eq 2 ]; then
  install "$1" "$2"
else
  for version in 2.1.352 2.1.330 2.0.77; do install claude "$version"; done
  for version in 0.180.0 0.170.0 0.150.0; do install codex "$version"; done
fi
