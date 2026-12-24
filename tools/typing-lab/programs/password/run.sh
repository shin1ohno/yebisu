#!/usr/bin/env bash
# Prompts that must show nothing of what is typed. Every one is the real
# program; no password here opens anything. Each prompt comes back, or drops
# to a plain `$ ` shell, so typing can be watched before and after it.
# Variants: read (default), read-p, getpass, sudo, passwd, ssh, git, and the
# ones that wait at a shell for the command to be typed:
#   shell   bash. Beside `read -s x` it can run `./mask '*'` (a prompt that
#           prints a mark for each key), `./slow` (says that it connects, asks
#           two seconds later), `./form` (a name, then a password, both behind
#           `> `) and `ssh -F ../ssh_config lab-host`
#   nobody  the same as a user who can `sudo true` and `passwd`
#   zsh, fish  their own `read -s x`
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project

# sshd runs as a child of ssh over a pipe: no port, no daemon.
ssh_setup() {
  ssh-keygen -q -t ed25519 -N '' -f "$LAB_RUN_DIR/host_key"
  mkdir -p /run/sshd
  cat >"$LAB_RUN_DIR/sshd_config" <<CONF
HostKey $LAB_RUN_DIR/host_key
PasswordAuthentication yes
KbdInteractiveAuthentication no
PubkeyAuthentication no
UsePAM no
PidFile none
CONF
  printf '%s %s\n' lab-host "$(cut -d' ' -f1-2 "$LAB_RUN_DIR/host_key.pub")" >"$LAB_RUN_DIR/known_hosts"
  cat >"$home/ssh_config" <<CONF
Host lab-host
  User nobody
  UserKnownHostsFile $LAB_RUN_DIR/known_hosts
  ProxyCommand /usr/sbin/sshd -i -f $LAB_RUN_DIR/sshd_config
CONF
}
asking_scripts() {
  cat >"$work/mask" <<'PY'
#!/usr/bin/env python3
import os, sys, termios, tty
mark = sys.argv[1] if len(sys.argv) > 1 else "*"
sys.stdout.write("Password: "); sys.stdout.flush()
old = termios.tcgetattr(0); tty.setraw(0); typed = ""
try:
    while (c := os.read(0, 1).decode("latin1")) not in "\r\n\x03":
        if c in "\x7f\x08":
            if typed: typed = typed[:-1]; os.write(1, b"\b" * len(mark) + b" " * len(mark) + b"\b" * len(mark))
        else: typed += c; os.write(1, mark.encode())
finally: termios.tcsetattr(0, termios.TCSADRAIN, old)
print(f"\n{len(typed)} characters")
PY
  printf '%s\n' '#!/bin/bash' 'echo "Connecting to lab-host..."' 'sleep 2' 'read -s -p "Enter it: " x' 'echo' 'echo "${#x} characters"' >"$work/slow"
  printf '%s\n' '#!/bin/bash' 'echo "User name"' 'read -p "> " name' 'echo "Its password"' 'read -s -p "> " x' 'echo' 'echo "hello $name"' >"$work/form"
  chmod 755 "$work/mask" "$work/slow" "$work/form"
}

# An interactive shell runs the command once, before its first prompt. So job
# control is on and the asking program is the foreground one, as in real use.
shell_with() {
  local prompt=(PS1='$ ' HISTFILE=/dev/null PROMPT_COMMAND="unset PROMPT_COMMAND; $1")
  shift
  lab_exec "${prompt[@]}" "$@" /bin/bash --noprofile --norc -i
}
# `nobody` has a locked password, so sudo and passwd ask and then refuse.
as_nobody() {
  work=/
  shell_with "$1" /usr/bin/setpriv --reuid=65534 --regid=65534 --clear-groups
}
case ${variant:=read} in
shell | ssh | zsh | fish) ssh_setup ;;
esac
asking_scripts
case $variant in
shell) lab_exec PS1='$ ' HISTFILE=/dev/null /bin/bash --noprofile --norc -i ;;
nobody)
  chmod 755 "$LAB_RUN_DIR" "$home" "$work"
  lab_exec PS1='$ ' HISTFILE=/dev/null HOME=/ /usr/bin/setpriv --reuid=65534 --regid=65534 \
    --clear-groups /bin/bash --noprofile --norc -i
  ;;
zsh) lab_exec PS1='lab%% ' HISTFILE=/dev/null /usr/bin/zsh -f -i ;;
fish)
  mkdir -p "$home/.config/fish"
  echo 'set -g fish_greeting' >"$home/.config/fish/config.fish"
  lab_exec /usr/bin/fish -i
  ;;
read) shell_with 'echo "Type the secret, then enter."; read -s secret; echo "${#secret} characters"' ;;
read-p) shell_with 'read -s -p "Password: " secret; echo; echo "${#secret} characters"' ;;
getpass) shell_with 'python3 -c "import getpass; print(len(getpass.getpass()), \"characters\")"' ;;
sudo) as_nobody 'sudo -k; sudo true' ;;
passwd) as_nobody 'passwd' ;;
git) shell_with "git ls-remote $mock/git/lab.git" ;;
ssh) shell_with "ssh -F $LAB_RUN_DIR/home/ssh_config lab-host" ;;
*) lab_unknown ;;
esac
