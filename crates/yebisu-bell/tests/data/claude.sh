#!/bin/sh
# Draws what an agent shows, on command, and keeps the keys it gets. Its name
# in a test is `claude`, which is how Herdr 1 recognises an agent; herdr-core
# hears of it through OSC 7501.
folder=$(dirname "$0")
stty raw -echo
exec 3<>"$folder/control"
report() { printf '\033]7501;state=%s:app=claude-code\033\\' "$1"; }
rule='------------------------------------------------------------'
rule=$(printf '%s' "$rule" | sed 's/-/─/g')
draw() {
  printf '\033[2J\033[H'
  case $1 in
  ask)
    printf '\r\n● \033[1mBash\033[0m(%s)\r\n\r\n%s\r\n Bash command\r\n\r\n   %s\r\n\r\n' "$2" "$rule" "$2"
    printf ' Do you want to proceed?\r\n ❯ 1. Yes\r\n   2. No\r\n\r\n'
    printf ' Esc to cancel · Tab to amend\r\n'
    report blocked:kind=permission
    ;;
  work)
    printf '\r\n✻ Thinking… (2s · esc to interrupt)\r\n\r\n%s\r\n❯ \r\n%s\r\n' "$rule" "$rule"
    report working
    ;;
  idle)
    printf '\r\n● Done.\r\n\r\n%s\r\n❯ \r\n%s\r\n  ? for shortcuts\r\n' "$rule" "$rule"
    report idle
    ;;
  esac
}
draw idle
(
  while read -r command rest <&3; do
    if [ "$command" = exit ]; then
      kill $$
      exit
    fi
    draw "$command" "$rest"
    date +%s%N >>"$folder/drawn"
  done
) &
# In the foreground, so that this shell keeps the terminal.
cat >"$folder/keys"
