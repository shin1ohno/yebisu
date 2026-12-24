#!/usr/bin/env bash
# Neovim. Variants: clean (default): its own defaults; prose: Markdown.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
. "$(dirname "$0")/../vim-files.sh"
lab_text_files
case ${variant:=clean} in
clean) lab_exec /usr/bin/nvim --clean -n +'set number' code.py ;;
prose) lab_exec /usr/bin/nvim --clean -n +'set wrap linebreak' prose.md ;;
*) lab_unknown ;;
esac
