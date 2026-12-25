//! The command that a host runs for a remote window. It finds `yebisu-modhost`
//! and becomes its `attach`, which relays standard input and output to the
//! program that keeps the windows. Nothing is installed or changed.

/// A shell without a login does not know these, so they are asked by name
/// too.
const PLACES: &str = r#""$(command -v yebisu-modhost 2>/dev/null || true)" "$HOME/.local/bin/yebisu-modhost" "$HOME/.cargo/bin/yebisu-modhost" "/opt/homebrew/bin/yebisu-modhost" "/usr/local/bin/yebisu-modhost""#;

/// The protocol of the windows. 1 is that of the mods alone, which an older
/// program speaks.
const PROTOCOL: u32 = 2;

/// What a shell answers when there is no such program.
pub(crate) const NOT_FOUND: u32 = 127;

/// The whole remote command, for any login shell.
pub(crate) fn attach() -> String {
    let script = format!(
        r#"for path in {PLACES}; do
    if [ -n "$path" ] && [ -f "$path" ] && [ -x "$path" ]; then
        exec "$path" attach --proto {PROTOCOL}
    fi
done
exit {NOT_FOUND}"#
    );
    format!("/bin/sh -c {}", quote(&script))
}

/// `text` as one word of a POSIX shell.
fn quote(text: &str) -> String {
    format!("'{}'", text.replace('\'', r"'\''"))
}

#[cfg(test)]
#[path = "command_tests.rs"]
mod tests;
