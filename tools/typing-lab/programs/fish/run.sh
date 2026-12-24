#!/usr/bin/env bash
# fish as it comes: syntax colours and autosuggestions from history.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project
[ "${variant:=default}" = default ] || lab_unknown
mkdir -p "$home/.config/fish" "$home/.local/share/fish"
echo 'set -g fish_greeting' >"$home/.config/fish/config.fish"
printf -- '- cmd: ls -la\n  when: 1700000000\n- cmd: git status\n  when: 1700000001\n- cmd: echo hello from history\n  when: 1700000002\n' \
  >"$home/.local/share/fish/fish_history"
lab_exec /usr/bin/fish -i
