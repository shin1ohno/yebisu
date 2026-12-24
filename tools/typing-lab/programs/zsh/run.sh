#!/usr/bin/env bash
# zsh. Variants: plain (default); plugins: a coloured prompt with a right-hand
# clock, zsh-autosuggestions and zsh-syntax-highlighting.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project
{
  echo 'HISTFILE=~/.zsh_history HISTSIZE=1000 SAVEHIST=1000'
  echo 'unsetopt beep'
  echo 'autoload -Uz compinit && compinit -u -d ~/.zcompdump'
  case ${variant:=plain} in
  plain) echo "PROMPT='lab%% '" ;;
  plugins)
    echo "PROMPT='%B%F{green}lab%f%b %F{blue}%~%f %(?.%F{green}.%F{red})❯%f '"
    echo "RPROMPT='%F{244}%T%f'"
    echo 'source /usr/share/zsh-autosuggestions/zsh-autosuggestions.zsh'
    echo 'source /usr/share/zsh-syntax-highlighting/zsh-syntax-highlighting.zsh'
    ;;
  *) lab_unknown ;;
  esac
} >"$home/.zshrc"
printf 'ls -la\ngit status\necho hello from history\n' >"$home/.zsh_history"
lab_exec ZDOTDIR="$home" /usr/bin/zsh -d -i
