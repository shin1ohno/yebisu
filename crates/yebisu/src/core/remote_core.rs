//! Finding Herdr 2 (`hc`, `herdr-core`) on a host, for the check that it is
//! installed and for the connection, both in the environment `remote_env`
//! builds. The login shell may not say where mise installs: its `latest` folder
//! is searched too (issue 1628), as the pinned client does for Herdr 1. The
//! client's own list for Herdr 2 (sheprd-client ssh/core.rs) has no mise.
//!
//! PATH first, then the usual folders, then mise. A mise shim reads project
//! files and can install tools, so it is the last choice, and only one that
//! the host itself put on PATH. Paths stay in variables and are never
//! evaluated. Both are scripts for `/bin/sh`: `remote_sh` starts them from any
//! login shell.
use super::remote_env::{own_socket, prepare};
use crate::{Error, Result};

/// Runs `$path` through each candidate; the loop's body follows.
const CANDIDATES: &str = r#"mise=${MISE_DATA_DIR:-${XDG_DATA_HOME:-$HOME/.local/share}/mise}
case "$mise" in /*) ;; *) mise=/nonexistent;; esac
for path in "$(command -v hc 2>/dev/null || :)" "$(command -v herdr-core 2>/dev/null || :)" "$HOME/.local/bin/hc" "$HOME/.local/bin/herdr-core" "$HOME/.cargo/bin/hc" "$HOME/.cargo/bin/herdr-core" /opt/homebrew/bin/hc /opt/homebrew/bin/herdr-core /usr/local/bin/hc /usr/local/bin/herdr-core "$mise"/installs/*herdr*/latest/bin/hc "$mise"/installs/*herdr*/latest/bin/herdr-core "$mise"/installs/*herdr*/latest/hc "$mise"/installs/*herdr*/latest/herdr-core "shim:$(command -v hc 2>/dev/null || :)" "shim:$(command -v herdr-core 2>/dev/null || :)"; do
    case "$path" in shim:*) path=${path#shim:};; */mise/shims/*|"$mise"/shims/*) continue;; esac
    case "$path" in /*) ;; *) continue;; esac
    [ -f "$path" ] && [ -x "$path" ] || continue
"#;

/// Prints `installed` and a NUL when the host has Herdr 2. Starts nothing.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
pub(crate) fn installed_script() -> String {
    prepare(&format!(
        "{CANDIDATES}    printf 'installed\\000'\n    exit 0\ndone\nexit 0"
    ))
}

/// Before the path that `path_script` prints.
pub(super) const PATH_MARK: &str = "yebisu-core:";

/// Prints [`PATH_MARK`], the program that `connect_script` would run, with
/// every link on its way followed, and a NUL. macOS has no `realpath` in all
/// its versions, so the links are followed here.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
pub(super) fn path_script() -> String {
    prepare(&format!(
        r#"{CANDIDATES}    while path=$(cd -P -- "${{path%/*}}/" && pwd -P)/${{path##*/}}; do
        link=$(readlink "$path" 2>/dev/null) || break
        case "$link" in /*) path=$link;; *) path=${{path%/*}}/$link;; esac
    done
    printf '{PATH_MARK}%s\000' "$path"
    exit 0
done
exit 0"#
    ))
}

/// Runs Herdr 2's `connect` for `session`; 127 when the host has none.
#[cfg_attr(not(any(target_os = "ios", test)), allow(dead_code))]
pub(super) fn connect_script(session: &str) -> Result<String> {
    // The pinned client's own check of a session name.
    sheprd_client::core_connect_command(session).map_err(|error| Error::Ssh(error.to_string()))?;
    let session = quoted(session);
    Ok(prepare(&format!(
        "{}{CANDIDATES}    exec \"$path\" connect --session {session}\ndone\nexit 127",
        own_socket(&session)
    )))
}

/// Prints Herdr 2's machine list as JSON, `limit` bytes at most, from the
/// server of `session`; nothing when the host has no Herdr 2. A part of a
/// script that `prepare` starts (`hosts/suggestions.rs`).
pub(crate) fn machines_script(session: &str, limit: usize) -> Result<String> {
    sheprd_client::core_connect_command(session).map_err(|error| Error::Ssh(error.to_string()))?;
    let session = quoted(session);
    Ok(format!(
        "{}{CANDIDATES}    HC_SESSION={session} \"$path\" machine ls --json </dev/null 2>/dev/null | head -c {limit}\n    break\ndone\n",
        own_socket(&session)
    ))
}

/// `text` as one single-quoted shell word.
fn quoted(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(all(test, unix))]
#[path = "remote_core_tests.rs"]
mod tests;
