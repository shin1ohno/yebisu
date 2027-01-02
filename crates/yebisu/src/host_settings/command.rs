//! A fixed reviewed reader, never a general command API. No dispatch capability.
use super::{ConfigPath, Error};
use std::fmt::Write as _;

pub(super) const READER: &str = include_str!("reader.py");
pub(super) const MAX_COMMAND_BYTES: usize = 16384;

pub(super) fn command(path: &ConfigPath) -> Result<String, Error> {
    command_with(READER, path)
}

/// The same command around another program text. Only the receiving fixtures'
/// mutants pass anything but `READER` (receiving_tests.rs).
pub(super) fn command_with(program: &str, path: &ConfigPath) -> Result<String, Error> {
    let script = script(program, path)?;
    // The program has line breaks, which a csh account would run one by one.
    let command = crate::remote_sh::command(&script);
    if command.len() > MAX_COMMAND_BYTES {
        return Err(Error::CommandTooLarge);
    }
    Ok(command)
}

/// What /bin/sh runs on the host.
pub(super) fn script(program: &str, path: &ConfigPath) -> Result<String, Error> {
    // Only the compiled-in literal is shell escaped. The data alphabet is hex.
    let literal = program.replace('\'', "'\\''");
    let mut script = format!("exec /usr/bin/python3 -I -S -B -c '{literal}' '");
    for byte in path.as_str().bytes() {
        write!(script, "{byte:02x}").map_err(|_| Error::CommandTooLarge)?;
    }
    script.push('\'');
    Ok(script)
}
