#!/usr/bin/env bash
# No line editor at all: cat, with the kernel's own echo.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
[ "${variant:=default}" = default ] || lab_unknown
echo 'cat: type, enter, ctrl+d'
lab_exec /bin/cat
