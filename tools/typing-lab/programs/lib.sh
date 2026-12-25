# Sourced by every <id>/run.sh. Gives a program a private home and an
# environment built from nothing.
#
# In:  LAB_RUN_DIR   an empty directory for this run
#      LAB_MOCK_URL  what mock_llm.py printed
#      LAB_VARIANT, LAB_VERSION, LAB_PROGS (all optional)
# Out: $home, $work, $variant, $mock, and lab_exec, which replaces this shell.

: "${LAB_RUN_DIR:?set LAB_RUN_DIR to an empty directory}"
: "${LAB_MOCK_URL:?set LAB_MOCK_URL to the URL mock_llm.py printed}"
case $LAB_MOCK_URL in
http://127.0.0.1:*) ;;
*) echo "LAB_MOCK_URL must be on 127.0.0.1" >&2 && exit 2 ;;
esac
LAB_RUN_DIR=$(cd "$LAB_RUN_DIR" && pwd)
if [ -n "$(ls -A "$LAB_RUN_DIR")" ]; then
  echo "LAB_RUN_DIR is not empty: $LAB_RUN_DIR" >&2
  exit 2
fi

umask 077
mock=${LAB_MOCK_URL%/}
home=$LAB_RUN_DIR/home
work=$home/demo
variant=${LAB_VARIANT:-}
progs=${LAB_PROGS:-/tmp/typing-lab-progs}
mkdir -p "$home/.config" "$home/.cache" "$home/.local/share" "$home/.local/state" "$work"

# The terminal facts Herdr gives its programs pass through; nothing else does.
# Any request beyond the mock goes to the mock as a proxy, which refuses it
# and writes the host into its log.
lab_env=(
  HOME="$home"
  PATH=/opt/node22/bin:/usr/local/bin:/usr/bin:/bin
  LANG=C.UTF-8
  SHELL=/bin/bash
  TERM="${TERM:-xterm-256color}"
  COLORTERM="${COLORTERM:-truecolor}"
  TERM_PROGRAM="${TERM_PROGRAM:-ghostty}"
  TMPDIR="$LAB_RUN_DIR/tmp"
  USER=lab
  LOGNAME=lab
  XDG_CACHE_HOME="$home/.cache"
  XDG_CONFIG_HOME="$home/.config"
  XDG_DATA_HOME="$home/.local/share"
  XDG_STATE_HOME="$home/.local/state"
  HTTP_PROXY="$mock" HTTPS_PROXY="$mock" http_proxy="$mock" https_proxy="$mock"
  NO_PROXY=127.0.0.1,localhost no_proxy=127.0.0.1,localhost
)
mkdir -p "$LAB_RUN_DIR/tmp"

# Homes that may hold this machine's own logins. An empty HOME is not enough:
# Claude Code also looks for a token at a fixed path under /home/claude.
lab_hidden=(/home/claude /root)

# Replaces this shell with the program, in a mount namespace where the hidden
# homes are empty. If they cannot be hidden, nothing starts.
lab_exec() {
  cd "$work"
  local path
  for path in "${lab_hidden[@]}"; do
    case $LAB_RUN_DIR/ in
    "$path"/*) echo "LAB_RUN_DIR must not be under $path" >&2 && exit 2 ;;
    esac
  done
  exec env -i "${lab_env[@]}" /usr/bin/unshare --mount --propagation private \
    /bin/bash --noprofile --norc -euc '
      count=$1; shift
      for path in "${@:1:count}"; do
        if [ -d "$path" ]; then mount -t tmpfs -o ro,size=4k tmpfs "$path"; fi
      done
      shift "$count"
      exec env "$@"' lab "${#lab_hidden[@]}" "${lab_hidden[@]}" "$@"
}

lab_unknown() {
  echo "unknown LAB_VARIANT: $variant" >&2
  exit 2
}

# A small project, so that completion and file mentions have something to find.
lab_project() {
  mkdir -p "$work/src" "$work/docs"
  printf '# demo\n\nA small project for the typing lab.\n' >"$work/README.md"
  printf 'def greet(name):\n    return f"hello, {name}"\n' >"$work/src/greet.py"
  printf 'from greet import greet\n\nassert greet("lab") == "hello, lab"\n' >"$work/src/test_greet.py"
  printf '# Notes\n\nThe echo must never lie.\n' >"$work/docs/notes.md"
}

# The same project with one commit: programs show the branch name.
lab_git_project() {
  lab_project
  env -i "${lab_env[@]}" GIT_CONFIG_NOSYSTEM=1 bash -c '
    git config --global user.name lab && git config --global user.email lab@example.invalid
    git config --global init.defaultBranch main
    cd "$1" && git init -q && git add -A && git commit -qm "Start"' _ "$work"
}
