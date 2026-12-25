#!/usr/bin/env bash
# GNU nano. Variants: default; softwrap: -S and syntax colours.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
. "$(dirname "$0")/../vim-files.sh"
lab_text_files
case ${variant:=default} in
default) lab_exec /usr/bin/nano --ignorercfiles prose.md ;;
softwrap)
  # Options, not a nanorc: for root nano takes the home of the password file.
  lab_exec /usr/bin/nano --softwrap --linenumbers code.py
  ;;
*) lab_unknown ;;
esac
