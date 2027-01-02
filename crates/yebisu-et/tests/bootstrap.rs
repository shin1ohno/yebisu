//! Start-up over SSH: the exec command, the stdin line etterminal parses, and
//! the bounded, strict reader of its `IDPASSKEY:` line
//! (ET:src/terminal/SshSetupHandler.cpp:18-49).

use yebisu_et::Error;
use yebisu_et::bootstrap::{COMMAND, IdPasskeyReader, OUTPUT_LIMIT, STDIN_LINE};

type TestResult = Result<(), Box<dyn std::error::Error>>;

const ID: &str = "Ab3dE5gH7jK9mN1p";
const PASSKEY: &str = "Xq7Rb2Lm9Tz4Kp1Wc8Vn3Hd6Fs5Jg0Ya";

fn line(id: &str, passkey: &str, after: &str) -> Vec<u8> {
    format!("IDPASSKEY:{id}/{passkey}{after}").into_bytes()
}

#[test]
fn the_command_uses_a_private_log_directory_and_candidate_paths() {
    for part in [
        "umask 077",
        "d=\"$HOME/.local/state/yebisu-et\"",
        "chmod 700 \"$d\"",
        "command -v etterminal",
        "/opt/homebrew/bin/etterminal",
        "/usr/local/bin/etterminal",
        "/usr/bin/etterminal",
        "exec \"$e\" -l \"$d\"",
    ] {
        assert!(COMMAND.contains(part), "missing {part}");
    }
    // The stdin line is never part of the command, so no argv carries it (T2).
    assert!(!COMMAND.contains("XXX"));
    assert!(!COMMAND.contains("IDPASSKEY"));
}

/// etterminal splits the line at the first `_` (TerminalStdinParsing.hpp)
/// and replaces an id that starts with `XXX` (TerminalMain.cpp:149-155).
#[test]
fn the_stdin_line_asks_etterminal_for_a_new_pair() -> TestResult {
    let text = std::str::from_utf8(STDIN_LINE)?;
    let text = text.strip_suffix('\n').ok_or("no newline")?;
    let (pair, term) = text.split_once('_').ok_or("no term")?;
    assert_eq!(term, "xterm-256color");
    let (id, passkey) = pair.split_once('/').ok_or("no slash")?;
    assert_eq!(id.len(), 16);
    assert!(id.starts_with("XXX"));
    assert_eq!(passkey.len(), 32);
    assert!(
        pair.bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'/')
    );
    Ok(())
}

#[test]
fn an_id_passkey_line_is_read() -> TestResult {
    let mut reader = IdPasskeyReader::default();
    let mut output = b"etterminal starting\n".to_vec();
    output.extend(line(ID, PASSKEY, "\n"));
    let (id, _passkey) = reader.push(&output)?.ok_or("no answer")?;
    assert_eq!(id.as_str(), ID);
    Ok(())
}

#[test]
fn a_line_split_across_reads_is_read_once_complete() -> TestResult {
    let whole = line(ID, PASSKEY, "\r\n");
    let (head, tail) = whole.split_at_checked(30).ok_or("short line")?;
    let mut reader = IdPasskeyReader::default();
    assert!(reader.push(head)?.is_none());
    // The payload is complete, but the byte after it is not known yet.
    let (body, end) = tail.split_at_checked(tail.len() - 2).ok_or("short line")?;
    assert!(reader.push(body)?.is_none());
    let (id, _passkey) = reader.push(end)?.ok_or("no answer")?;
    assert_eq!(id.as_str(), ID);
    Ok(())
}

#[test]
fn a_line_that_ends_the_output_counts() -> TestResult {
    let mut reader = IdPasskeyReader::default();
    assert!(reader.push(&line(ID, PASSKEY, ""))?.is_none());
    let (id, _passkey) = reader.finish()?;
    assert_eq!(id.as_str(), ID);
    Ok(())
}

#[test]
fn malformed_lines_are_refused() {
    let refused = |output: Vec<u8>| {
        let mut reader = IdPasskeyReader::default();
        matches!(reader.push(&output), Err(Error::IdPasskey))
    };
    // Something other than whitespace after the passkey.
    assert!(refused(line(ID, PASSKEY, "x")));
    // A 15-character id puts the slash in the wrong place.
    assert!(refused(line(&ID[..15], &format!("{PASSKEY}a"), "\n")));
    // Characters outside letters and digits.
    assert!(refused(line("Ab3dE5gH7jK9mN1-", PASSKEY, "\n")));
    assert!(refused(line(ID, "Xq7Rb2Lm9Tz4Kp1Wc8Vn3Hd6Fs5Jg0Y!", "\n")));
    // The placeholder passkey of the stdin line, printed back.
    assert!(refused(line(
        "XXX0000000000000",
        "00000000000000000000000000000000",
        "\n"
    )));
}

#[test]
fn a_short_output_without_a_line_is_refused_at_its_end() {
    let mut reader = IdPasskeyReader::default();
    assert!(matches!(reader.push(b"etterminal: missing id"), Ok(None)));
    assert!(matches!(reader.finish(), Err(Error::IdPasskey)));
    let mut cut = IdPasskeyReader::default();
    assert!(matches!(cut.push(&line(ID, &PASSKEY[..20], "")), Ok(None)));
    assert!(matches!(cut.finish(), Err(Error::IdPasskey)));
}

#[test]
fn output_before_the_line_is_bounded() {
    let mut reader = IdPasskeyReader::default();
    let noise = vec![b'n'; 1024];
    let mut refused = false;
    for _ in 0..(OUTPUT_LIMIT / noise.len() + 4) {
        match reader.push(&noise) {
            Ok(None) => {}
            Err(Error::BootstrapOutput(limit)) => {
                assert_eq!(limit, OUTPUT_LIMIT);
                refused = true;
                break;
            }
            _ => break,
        }
    }
    assert!(refused);
    // A line that starts within the bound is still read.
    let mut reader = IdPasskeyReader::default();
    let mut output = vec![b'n'; OUTPUT_LIMIT - 1];
    output.extend(line(ID, PASSKEY, "\n"));
    assert!(matches!(reader.push(&output), Ok(Some(_))));
}

/// Runs the real command with a stand-in etterminal that prints the umask it
/// was given.
#[cfg(unix)]
#[test]
fn issue_1104_the_hosts_programs_keep_the_users_umask() -> TestResult {
    use std::os::unix::fs::PermissionsExt as _;
    let home = std::path::Path::new(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("umask-{}", std::process::id()));
    let bin = home.join("bin");
    std::fs::create_dir_all(&bin)?;
    let etterminal = bin.join("etterminal");
    std::fs::write(&etterminal, "#!/bin/sh\numask\n")?;
    std::fs::set_permissions(&etterminal, std::fs::Permissions::from_mode(0o755))?;
    let output = std::process::Command::new("/bin/sh")
        .args(["-c", "umask 022; exec /bin/sh -c \"$1\"", "sh", COMMAND])
        .env("HOME", &home)
        .env("PATH", format!("{}:/usr/bin:/bin", bin.display()))
        .output()?;
    let logs = std::fs::metadata(home.join(".local/state/yebisu-et"))?;
    std::fs::remove_dir_all(&home)?;
    assert!(output.status.success(), "{output:?}");
    let given = String::from_utf8(output.stdout)?;
    assert_eq!(given.trim_start_matches('0').trim(), "22");
    assert_eq!(logs.permissions().mode() & 0o777, 0o700);
    Ok(())
}
