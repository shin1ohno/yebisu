#!/usr/bin/env bash
# bash with one of three prompts. Variants: plain (default), color, twoline.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project
printf 'ls -la\ngit status\necho hello from history\n' >"$home/.bash_history"
case ${variant:=plain} in
plain) prompt='$ ' ;;
color) prompt='\[\e[01;32m\]lab@ipad\[\e[00m\]:\[\e[01;34m\]\w\[\e[00m\]$ ' ;;
twoline) prompt='\n\[\e[38;5;244m\]┌─[\[\e[1;36m\]lab@typing-lab\[\e[0;38;5;244m\]]─[\[\e[1;34m\]\w\[\e[0;38;5;244m\]]─[\[\e[33m\]\t\[\e[38;5;244m\]]\n└─\[\e[1;32m\]❯\[\e[0m\] ' ;;
*) lab_unknown ;;
esac
lab_exec PS1="$prompt" HISTFILE="$home/.bash_history" /bin/bash --noprofile --norc -i
