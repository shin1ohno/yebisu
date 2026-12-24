#!/usr/bin/env bash
# Prompts that must show nothing of what is typed. Every one is the real
# program; no password here opens anything. Each prompt comes back, or drops
# to a plain `$ ` shell, so typing can be watched before and after it.
# Variants: read (default), read-p, getpass, sudo, passwd, ssh, git.
set -euo pipefail
. "$(dirname "$0")/../lib.sh"
lab_project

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
read) shell_with 'echo "Type the secret, then enter."; read -s secret; echo "${#secret} characters"' ;;
read-p) shell_with 'read -s -p "Password: " secret; echo; echo "${#secret} characters"' ;;
getpass) shell_with 'python3 -c "import getpass; print(len(getpass.getpass()), \"characters\")"' ;;
sudo) as_nobody 'sudo -k; sudo true' ;;
passwd) as_nobody 'passwd' ;;
git) shell_with "git ls-remote $mock/git/lab.git" ;;
ssh)
  # sshd runs as a child of ssh over a pipe: no port, no daemon.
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
  shell_with "ssh -F /dev/null -o UserKnownHostsFile=$LAB_RUN_DIR/known_hosts \
    -o ProxyCommand='/usr/sbin/sshd -i -f $LAB_RUN_DIR/sshd_config' nobody@lab-host"
  ;;
*) lab_unknown ;;
esac
