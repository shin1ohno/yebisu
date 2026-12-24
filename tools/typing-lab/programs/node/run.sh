#!/usr/bin/env bash
# The Node.js prompt. Variants: default; it previews results while you type.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project
[ "${variant:=default}" = default ] || lab_unknown
printf 'console.log("hello")\n' >"$home/.node_repl_history"
lab_exec NODE_REPL_HISTORY="$home/.node_repl_history" node
