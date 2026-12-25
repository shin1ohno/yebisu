#!/usr/bin/env bash
# less on a long file: letters are commands here, not text.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
[ "${variant:=default}" = default ] || lab_unknown
for number in $(seq 1 400); do
  echo "$number The quick brown fox jumps over the lazy dog. 日本語の行。"
done >"$work/long.txt"
lab_exec LESSHISTFILE=- LESSCHARSET=utf-8 /usr/bin/less long.txt
