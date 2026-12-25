//! The one way a script reaches a host. sshd hands a command to the login
//! shell, which may be nushell, fish or csh: none of them reads a POSIX
//! script, and each quotes in its own way. So the command is one program
//! with plain single-quoted words, and /bin/sh turns the words after its own
//! back into the script. They hold no quote, backslash pair, newline or `!`,
//! which are what those shells read differently inside single quotes, and
//! none is longer than an old csh takes ("Word too long" at 8 KiB).

/// The longest word, in bytes.
const WORD: usize = 4000;

/// `script` as a command any login shell can start.
pub(crate) fn command(script: &str) -> String {
    let mut words = String::with_capacity(script.len() + script.len() / 4);
    let mut length = 0;
    for ch in script.chars() {
        let mut plain = [0; 4];
        let part = match ch {
            '\\' => r"\0134",
            '\'' => r"\0047",
            '!' => r"\0041",
            '\n' => r"\0012",
            ch => ch.encode_utf8(&mut plain),
        };
        if length + part.len() > WORD {
            words.push_str("' '");
            length = 0;
        }
        words.push_str(part);
        length += part.len();
    }
    // `printf` takes its format again for every word, so they come out joined.
    format!(r#"/bin/sh -c 'eval "$(printf %b "$@")"' sh '{words}'"#)
}

#[cfg(test)]
#[path = "remote_sh_tests.rs"]
mod tests;
