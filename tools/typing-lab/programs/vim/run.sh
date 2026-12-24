#!/usr/bin/env bash
# Vim. Variants: none (default): no vimrc, showmode; rc: a usual vimrc on a
# Python file; prose: Markdown with soft wrap.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
. "$(dirname "$0")/../vim-files.sh"
lab_text_files
case ${variant:=none} in
none) lab_exec /usr/bin/vim -u NONE -N -i NONE -n --cmd 'set showmode encoding=utf-8' code.py ;;
rc)
  cat >"$home/.vimrc" <<'RC'
set nocompatible encoding=utf-8
syntax on
filetype plugin indent on
set autoindent expandtab shiftwidth=4 softtabstop=4
set number ruler showcmd showmode showmatch hlsearch incsearch
set laststatus=2 background=dark scrolloff=3
RC
  lab_exec /usr/bin/vim -i NONE -n code.py
  ;;
prose)
  cat >"$home/.vimrc" <<'RC'
set nocompatible encoding=utf-8
syntax on
filetype plugin indent on
set wrap linebreak breakindent showmode ruler laststatus=2
RC
  lab_exec /usr/bin/vim -i NONE -n prose.md
  ;;
*) lab_unknown ;;
esac
