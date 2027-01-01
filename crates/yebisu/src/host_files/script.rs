//! The scripts a host runs, for its /bin/sh (`remote_sh.rs`). Each is fixed
//! text around single-quoted words, writes nothing, and prints `START` before
//! its answer, so what a login profile prints is told apart.
use super::{Error, HostPath, MAX_FILE, path::quote};

pub(crate) const START: &[u8] = b"\x1eyebisu-files-1\x1e";
/// Bytes of profile output looked through for `START`.
const MAX_PROFILE: usize = 64 * 1024;

const MISSING: i32 = 44;
const FOLDER: i32 = 45;
const SPECIAL: i32 = 46;
const DENIED: i32 = 47;
const LARGE: i32 = 48;

/// Sets `p` to `path`, with the login folder for `~`.
fn head(path: &HostPath) -> String {
    format!(
        r#"p={}
case $p in
    '~') p=$HOME ;;
    '~/'*) p=$HOME/${{p#??}} ;;
esac
printf '\036yebisu-files-1\036'
[ -e "$p" ] || exit {MISSING}
"#,
        quote(path.as_str())
    )
}

/// Prints one regular file, as much of it as there was at first: a log may
/// grow meanwhile. A file that says it is empty, as those of `/proc` do, is
/// not read, as some of them never end.
pub(crate) fn read(path: &HostPath) -> String {
    format!(
        r#"{}[ -d "$p" ] && exit {FOLDER}
[ -f "$p" ] || exit {SPECIAL}
[ -r "$p" ] || exit {DENIED}
[ -s "$p" ] || exit 0
n=$(wc -c < "$p") || exit {DENIED}
[ "$n" -gt {MAX_FILE} ] && exit {LARGE}
exec head -c $((n)) < "$p"
"#,
        head(path)
    )
}

/// git as these scripts run it: nothing a repository names is started and
/// nothing is fetched. `check-ignore` compares no file, so no filter runs.
const GIT: &str = r#"unset GIT_DIR GIT_WORK_TREE GIT_INDEX_FILE GIT_CONFIG_PARAMETERS GIT_CONFIG_COUNT
export GIT_OPTIONAL_LOCKS=0 GIT_NO_LAZY_FETCH=1 GIT_ALLOW_PROTOCOL=none GIT_TERMINAL_PROMPT=0 GIT_PAGER=cat LC_ALL=C
g() {
    exec git --no-pager -c core.fsmonitor= -c core.hooksPath=/dev/null "$@"
}
"#;

/// Seconds git gets to say what it ignores.
const GIT_TIME: u32 = 5;

/// Ends an answer that was not cut short.
pub(super) const END: &[u8] = b"\0yebisu-end";

/// Names kept of one folder.
pub(crate) const MAX_NAMES: usize = 2000;

/// Prints a folder's names, each after its kind (`d`, `f` or `o`) and before
/// a NUL; an empty one; the names git ignores there, each after `./`; and
/// `1` or `0`, whether there are more names. A repository can make git wait for
/// ever, with a FIFO for `.gitignore`: it is ended then and nothing is ignored.
pub(crate) fn list(path: &HostPath) -> String {
    format!(
        r#"{}[ -d "$p" ] || exit {SPECIAL}
cd "$p" 2>/dev/null && [ -r . ] || exit {DENIED}
{GIT}
names() {{
    n=0
    more=0
    for f in * .[!.]* ..?*; do
        [ -e "$f" ] || [ -h "$f" ] || continue
        [ "$f" = .git ] && continue
        [ $n -ge {MAX_NAMES} ] && more=1 && break
        n=$((n + 1))
        if [ "$1" ]; then
            printf './%s\0' "$f"
        elif [ -d "$f" ]; then
            printf 'd%s\0' "$f"
        elif [ -f "$f" ]; then
            printf 'f%s\0' "$f"
        else
            printf 'o%s\0' "$f"
        fi
    done
}}
names ''
printf '\0'
names ./ | g check-ignore -z --stdin 2>/dev/null &
git=$!
(sleep {GIT_TIME}; kill $git) </dev/null >/dev/null 2>&1 &
wait $git 2>/dev/null
kill $! 2>/dev/null
printf '\0%s\0yebisu-end' "$more"
"#,
        head(path)
    )
}

/// The answer in what a script printed and how it ended.
pub(super) fn answer(code: Option<i32>, mut bytes: Vec<u8>) -> Result<Vec<u8>, Error> {
    let window = &bytes[..bytes.len().min(MAX_PROFILE)];
    let start = window
        .windows(START.len())
        .position(|part| part == START)
        .ok_or(Error::Host)?;
    match code {
        Some(0) => {}
        Some(MISSING) => return Err(Error::Missing),
        Some(FOLDER) => return Err(Error::Folder),
        Some(SPECIAL) => return Err(Error::Special),
        Some(DENIED) => return Err(Error::Denied),
        Some(LARGE) => return Err(Error::TooLarge),
        _ => return Err(Error::Host),
    }
    bytes.drain(..start + START.len());
    Ok(bytes)
}

#[cfg(test)]
#[path = "script_tests.rs"]
mod tests;
