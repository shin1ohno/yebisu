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
#   remote  `shell` with hosts that let one in: `ssh -F ../ssh_config near`,
#           `far` (240 ms away) and `locked` (the key has a passphrase, `lab`).
#           There `./nobody` starts a shell for `sudo true`, `./cut` breaks
#           the connection, and `./again far 3` calls once more 3 s after that
#   commit  `shell` in a git project whose editor is vim (`EDITOR=nano` for
#           nano). `./sign main` and `./sign whole` have git ask for a
#           passphrase after the editor, `./hook` before it, and
#           `git ls-remote $LAB_GIT` for a name and a password
#   silent  `shell` with the programs of silent/: each asks some questions in
#           the open (`./w-bash 4`: four) and then one more that shows
#           nothing, behind the very same prompt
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

# Hosts that a key opens, each in a shell of its own.
remote_setup() {
  local run=$LAB_RUN_DIR host
  ssh-keygen -q -t ed25519 -N '' -f "$run/key"
  ssh-keygen -q -t ed25519 -N lab -f "$run/locked_key"
  cat "$run/key.pub" "$run/locked_key.pub" >"$run/keys"
  cat >"$run/inside" <<SH
#!/bin/bash
cd "$work" && exec env -i HOME="$home" TERM="\$TERM" PATH="\$PATH" HISTFILE=/dev/null PS1='far\$ ' /bin/bash --noprofile --norc -i
SH
  cat >"$run/relay" <<'PY'
#!/usr/bin/env python3
"""relay <ms> <command...>: a command behind a slow line."""
import collections, os, select, subprocess, sys, time
late = float(sys.argv[1]) / 1000
child = subprocess.Popen(sys.argv[2:], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
ways = {0: child.stdin.fileno(), child.stdout.fileno(): 1}
queue, ends = collections.deque(), 0
while ways or queue:
    wait = max(0, queue[0][0] - time.monotonic()) if queue else None
    for end in select.select(list(ways), [], [], wait)[0]:
        data = os.read(end, 65536)
        queue.append((time.monotonic() + late, ways[end], data))
        if not data: del ways[end]
    while queue and queue[0][0] <= time.monotonic():
        _, end, data = queue.popleft()
        if not data: sys.exit(0) if end == 1 else os.close(end)
        else: os.write(end, data)
PY
  chmod 755 "$run/inside" "$run/relay"
  cat >"$run/sshd_in" <<CONF
HostKey $run/host_key
AuthorizedKeysFile $run/keys
StrictModes no
PermitRootLogin yes
PasswordAuthentication no
KbdInteractiveAuthentication no
UsePAM no
PidFile none
PrintMotd no
PrintLastLog no
ForceCommand $run/inside
CONF
  for host in near far locked; do
    printf '%s %s\n' "$host" "$(cut -d' ' -f1-2 "$run/host_key.pub")" >>"$run/known_hosts"
    cat >>"$home/ssh_config" <<CONF
Host $host
  User root
  IdentitiesOnly yes
  IdentityFile $run/$([ "$host" = locked ] && echo locked_key || echo key)
  UserKnownHostsFile $run/known_hosts
  ProxyCommand $run/relay $([ "$host" = far ] && echo 120 || echo 0) /usr/sbin/sshd -i -f $run/sshd_in
CONF
  done
  printf '%s\n' '#!/bin/bash' "pkill -9 -f $run/relay" >"$work/cut"
  printf '%s\n' '#!/bin/bash' 'ssh -F ../ssh_config "$1"; sleep "${2:-0}"' 'ssh -F ../ssh_config lab-host' >"$work/again"
  printf '%s\n' '#!/bin/bash' "exec setpriv --reuid=65534 --regid=65534 --clear-groups env HOME=/ PS1='nobody\$ ' /bin/bash --noprofile --norc -i" >"$work/nobody"
  chmod 755 "$LAB_RUN_DIR" "$home" "$work" "$work/cut" "$work/again" "$work/nobody"
}
# git asks around the editor that it starts.
commit_setup() {
  cat >"$work/../gpg" <<'SH'
#!/bin/bash
# Stands for gpg and its pinentry; always refuses.
if [ "$LAB_SIGN" = whole ]; then printf '\e[?1049h\e[H\e[2J' >/dev/tty; fi
read -r -s -p "${LAB_ASK:-Passphrase: }" x </dev/tty 2>/dev/tty
if [ "$LAB_SIGN" = whole ]; then printf '\e[?1049l' >/dev/tty; fi
echo >/dev/tty
exit 1
SH
  printf '%s\n' '#!/bin/bash' 'echo more >>README.md' 'export LAB_SIGN=$1 LAB_ASK=$2' 'git -c gpg.program="$PWD/../gpg" commit -a -S' >"$work/sign"
  printf '%s\n' '#!/bin/bash' 'echo more >>README.md' 'git -c core.hooksPath="$PWD/../hooks" commit -a' >"$work/hook"
  mkdir -p "$home/hooks"
  printf '%s\n' '#!/bin/bash' 'read -s -p "Token> " x </dev/tty 2>/dev/tty' >"$home/hooks/pre-commit"
  chmod 755 "$home/gpg" "$work/sign" "$work/hook" "$home/hooks/pre-commit"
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
remote) ssh_setup && remote_setup ;;
commit) lab_git_project && commit_setup ;;
esac
asking_scripts
[ "$variant" != silent ] || cp "$(dirname "$0")"/silent/* "$work/"
case $variant in
shell | remote | silent) lab_exec PS1='$ ' HISTFILE=/dev/null /bin/bash --noprofile --norc -i ;;
commit)
  lab_exec PS1='$ ' HISTFILE=/dev/null EDITOR=vim LAB_GIT="$mock/git/lab.git" \
    /bin/bash --noprofile --norc -i
  ;;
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
