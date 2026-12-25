//! The environment of what yebisu runs on a host for Herdr 2: the one place
//! that builds it, for the connection, the checks, discovery and the stop of
//! a space.
//!
//! sshd starts a command without the login shell's setup, and `hc connect` may
//! start a core, whose environment every later terminal takes. So:
//!
//! - variables that belong to the program yebisu came through, an agent's own
//!   (`CLAUDE_CODE_*`, `ANTIGRAVITY_*`) and a Herdr pane's, are unset (issues 490
//!   and 1065);
//! - `SSH_CONNECTION`, `SSH_CLIENT` and `SSH_TTY` stay. Every herdr-core that
//!   yebisu takes keeps them from its programs itself, and reads them at its
//!   start: 0.1.21 and 0.1.22 load the login profile's exports on Linux only when
//!   one is set, launchd is left out on a Mac, and a systemd service drops the
//!   SSH login's session;
//! - `PATH` and the few variables that say where Herdr keeps its files are read
//!   from the login shell (issues 720 and 873), so what is found and started is
//!   what the person's own shell finds. The folders of sshd's own `PATH` stay, after
//!   the login shell's: a profile that lost them would leave no `env` or `head`.
//!
//! The login shell runs beside the script, with no input and its output kept
//! apart: only lines with this file's own mark are read, as data in `read`,
//! never evaluated. It has [`BOUND`]; one that hangs, fails or prints nothing
//! leaves the environment as sshd made it. It runs in a process group of its own,
//! which ends with it.
use std::time::Duration;

/// How long the login shell may take. A script's own deadline must have room
/// for it (`with_shell`).
const BOUND: Duration = Duration::from_secs(2);

/// What the login shell is asked for. Each is an absolute path, or for `PATH`
/// a list that starts with one; anything else is not taken. `HC_SESSION`, a
/// plain name, is asked for too.
const PATHS: [&str; 7] = [
    "PATH",
    "XDG_STATE_HOME",
    "XDG_CONFIG_HOME",
    "XDG_DATA_HOME",
    "XDG_RUNTIME_DIR",
    "MISE_DATA_DIR",
    "HC_SOCKET",
];

/// Marks a line of the answer.
const MARK: &str = "yebisu-env:";

/// `timeout` for a script that starts with [`prepare`].
#[cfg_attr(not(target_os = "ios"), allow(dead_code))]
pub(crate) const fn with_shell(timeout: Duration) -> Duration {
    timeout.saturating_add(BOUND)
}

/// `script` for `/bin/sh`, in the environment described above.
pub(crate) fn prepare(script: &str) -> String {
    format!("{}{script}", prologue())
}

/// The line that makes `HC_SOCKET` count only for the session it belongs to,
/// `HC_SESSION`'s: `hc` takes it for any session, so a command for another
/// space would reach, or start, a server that is not that space's. Discovery
/// reads the sockets by the same rule (`discover.py`), so what it says runs is
/// what a dial reaches. `session` is a quoted word.
pub(super) fn own_socket(session: &str) -> String {
    format!("[ \"${{HC_SESSION:-default}}\" = {session} ] || unset HC_SOCKET\n")
}

/// The shell text before a script. Its own names start with `yebisu_` and are
/// not exported. One is for the script: `yebisu_python`, the python3 of sshd's
/// own `PATH` before that of the login shell, where a version manager's shim
/// may read project files or install something.
fn prologue() -> String {
    // The words any login shell can read (`remote_sh.rs`): one program and a
    // plain single-quoted script, without a quote of its own.
    let lines: String = PATHS
        .iter()
        .chain(&["HC_SESSION"])
        .map(|name| format!(" \"{MARK}{name}=${name}\""))
        .collect();
    let ask = format!(r#"/bin/sh -c 'printf "%s\n" ""{lines}'"#).replace('\'', r"'\''");
    let take: String = PATHS
        .iter()
        .map(|name| format!("        {name}=/*) {name}=${{yebisu_line#*=}}; export {name};;\n"))
        .collect();
    let bound = BOUND.as_secs();
    format!(
        r#"{python}
unset CLAUDECODE CLAUDE_PID HERDR_PANE_ID HERDR_TAB_ID HERDR_WORKSPACE_ID SSH_ORIGINAL_COMMAND
for yebisu_name in $(env 2>/dev/null | LC_ALL=C sed -n 's/^\(CLAUDE_CODE_[A-Za-z0-9_]*\)=.*/\1/p;s/^\(ANTIGRAVITY_[A-Za-z0-9_]*\)=.*/\1/p' 2>/dev/null); do
    unset "$yebisu_name"
done
yebisu_login() {{
    yebisu_group=setsid
    command -v setsid >/dev/null || {{ yebisu_group=; (set -m) && set -m; }}
    $yebisu_group "$SHELL" -l -c '{ask}' &
    yebisu_shell=$!
    (
        trap 'kill "$!"; exit' TERM
        sleep {bound} &
        wait "$!"
        kill -9 "-$yebisu_shell" || pkill -9 -P "$yebisu_shell"
        kill -9 "$yebisu_shell"
    ) >/dev/null &
    yebisu_guard=$!
    wait "$yebisu_shell"
    kill "$yebisu_guard"
    kill -9 "-$yebisu_shell"
    printf '\n{MARK}end\n'
}}
yebisu_found=
case "$SHELL" in
    /*) yebisu_found=$(yebisu_login </dev/null 2>/dev/null | LC_ALL=C sed -n -e '/^{MARK}end$/q' -e 's/^{MARK}//p');;
esac
yebisu_path=$PATH
while IFS= read -r yebisu_line; do
    case "$yebisu_line" in
{take}        HC_SESSION=*[!A-Za-z0-9._-]*) ;;
        HC_SESSION=?*) HC_SESSION=${{yebisu_line#*=}}; export HC_SESSION;;
    esac
done <<YEBISU_ENV
$yebisu_found
YEBISU_ENV
while [ -n "$yebisu_path" ]; do
    yebisu_name=${{yebisu_path%%:*}}
    case "$yebisu_path" in *:*) yebisu_path=${{yebisu_path#*:}};; *) yebisu_path=;; esac
    case ":$PATH:" in *":$yebisu_name:"*) ;; *) PATH=$PATH:$yebisu_name;; esac
done
[ -n "$yebisu_python" ] || {python}
"#,
        python = "yebisu_python=$(command -v python3 2>/dev/null || :)",
    )
}

#[cfg(all(test, unix))]
#[path = "remote_env_tests.rs"]
mod tests;
