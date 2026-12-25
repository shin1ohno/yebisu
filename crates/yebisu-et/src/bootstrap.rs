//! Start-up over SSH (docs/et-transport.md, C-ET "Start-up"): the command an
//! SSH exec channel runs, the line written to its standard input, and a
//! bounded, strict reader of the `IDPASSKEY:` line etterminal prints.
//!
//! The C++ client puts the stdin line in an argv `echo`
//! (ET:src/terminal/SshSetupHandler.cpp:98-99); this client writes it to the
//! channel's standard input instead, and the line carries no secret: its `XXX`
//! prefix makes etterminal draw a new id and passkey
//! (ET:src/terminal/TerminalMain.cpp:149-155), which it prints once
//! (ET:src/terminal/TerminalMain.cpp:233).

use zeroize::Zeroize;

use crate::secret::{CLIENT_ID_LEN, ClientId, PASSKEY_LEN, Passkey};
use crate::{Error, Result};

/// The command for the SSH exec channel. It makes the private log directory
/// (mode 700, which also hides the client id in etterminal's log name, T10),
/// finds etterminal among the candidate paths and runs it with `-l`.
/// etterminal waits only 1 s for the stdin line
/// (ET:src/terminal/TerminalMain.cpp:120-138), so the caller writes
/// [`STDIN_LINE`] as soon as the channel opens. The strict umask ends with
/// the directory: etterminal, a herdr-core it starts and every program in its
/// terminals keep the user's own.
pub const COMMAND: &str = concat!(
    "d=\"$HOME/.local/state/yebisu-et\"; ",
    "(umask 077; mkdir -p \"$d\") && chmod 700 \"$d\" || exit 1; ",
    "for e in \"$(command -v etterminal)\" /opt/homebrew/bin/etterminal ",
    "/usr/local/bin/etterminal /usr/bin/etterminal; do ",
    "if [ -n \"$e\" ] && [ -x \"$e\" ]; then exec \"$e\" -l \"$d\"; fi; ",
    "done; ",
    "echo 'yebisu-et: etterminal not found' >&2; exit 127",
);

/// The stdin line: a 16-character id that starts with `XXX`, as the C++ client
/// sends (ET:src/terminal/SshSetupHandler.cpp:184-188), a placeholder passkey
/// and the TERM after the first `_` (ET:src/terminal/TerminalStdinParsing.hpp:18-28).
pub const STDIN_LINE: &[u8] = b"XXX0000000000000/00000000000000000000000000000000_xterm-256color\n";

/// The most output read before the `IDPASSKEY:` line must have started.
pub const OUTPUT_LIMIT: usize = 64 * 1024;

const MARKER: &[u8] = b"IDPASSKEY:";
/// The placeholder passkey of [`STDIN_LINE`]; etterminal never prints it back.
const PLACEHOLDER_PASSKEY: &[u8] = b"00000000000000000000000000000000";
/// `<id>/<passkey>`.
const PAYLOAD_LEN: usize = CLIENT_ID_LEN + 1 + PASSKEY_LEN;
/// Room for a line whose marker starts within [`OUTPUT_LIMIT`] and the byte
/// after it. The buffer never grows past it, so no copy of the passkey is
/// left behind by a reallocation.
const CAPACITY: usize = OUTPUT_LIMIT + MARKER.len() + PAYLOAD_LEN + 1;

/// Reads etterminal's output until its `IDPASSKEY:` line, and wipes what it
/// read once it has an answer or drops.
pub struct IdPasskeyReader {
    output: Vec<u8>,
}

impl Default for IdPasskeyReader {
    fn default() -> Self {
        Self {
            output: Vec::with_capacity(CAPACITY),
        }
    }
}

impl Drop for IdPasskeyReader {
    fn drop(&mut self) {
        self.output.zeroize();
    }
}

impl IdPasskeyReader {
    /// Adds output; returns the id and passkey once the line is complete.
    /// As the C++ client does (ET:src/terminal/SshSetupHandler.cpp:18-49), the
    /// first marker counts and must be followed by 16 letters or digits, a
    /// `/`, 32 letters or digits, and whitespace or the end of the output.
    pub fn push(&mut self, bytes: &[u8]) -> Result<Option<(ClientId, Passkey)>> {
        let room = CAPACITY.saturating_sub(self.output.len());
        self.output
            .extend_from_slice(bytes.get(..room.min(bytes.len())).unwrap_or_default());
        match self.parse(false) {
            Ok(None) if self.output.len() >= CAPACITY => {
                self.output.zeroize();
                Err(Error::BootstrapOutput(OUTPUT_LIMIT))
            }
            Ok(None) => Ok(None),
            answer => {
                self.output.zeroize();
                answer
            }
        }
    }

    /// The output has ended: a line that ends with it counts.
    pub fn finish(self) -> Result<(ClientId, Passkey)> {
        self.parse(true)?.ok_or(Error::IdPasskey)
    }

    fn parse(&self, ended: bool) -> Result<Option<(ClientId, Passkey)>> {
        let Some(start) = self
            .output
            .windows(MARKER.len())
            .position(|window| window == MARKER)
        else {
            return Ok(None);
        };
        let rest = self
            .output
            .get(start + MARKER.len()..)
            .ok_or(Error::IdPasskey)?;
        let Some((payload, after)) = rest.split_at_checked(PAYLOAD_LEN) else {
            return if ended {
                Err(Error::IdPasskey)
            } else {
                Ok(None)
            };
        };
        match after.first() {
            None if !ended => return Ok(None),
            None | Some(b' ' | b'\t' | b'\n' | b'\r') => {}
            Some(_) => return Err(Error::IdPasskey),
        }
        let Some((id, rest)) = payload.split_at_checked(CLIENT_ID_LEN) else {
            return Err(Error::IdPasskey);
        };
        let Some((b'/', passkey)) = rest.split_first() else {
            return Err(Error::IdPasskey);
        };
        if passkey == PLACEHOLDER_PASSKEY {
            return Err(Error::IdPasskey);
        }
        let client_id = ClientId::from_ascii(id).map_err(|_| Error::IdPasskey)?;
        let passkey = Passkey::from_ascii(passkey).map_err(|_| Error::IdPasskey)?;
        Ok(Some((client_id, passkey)))
    }
}
