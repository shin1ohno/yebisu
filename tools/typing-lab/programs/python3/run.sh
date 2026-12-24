#!/usr/bin/env bash
# The Python prompt. Variants: pyrepl (default; the coloured one since 3.13)
# and readline (the plain one).
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project
printf 'print("hello")\n' >"$home/.python_history"
case ${variant:=pyrepl} in
pyrepl) ;;
readline) lab_env+=(PYTHON_BASIC_REPL=1) ;;
*) lab_unknown ;;
esac
lab_exec PYTHON_HISTORY="$home/.python_history" PYTHONNOUSERSITE=1 python3 -q
