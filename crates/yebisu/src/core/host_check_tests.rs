use super::*;
use std::{os::unix::fs::PermissionsExt as _, path::Path, process::Command};

#[test]
fn issue_1865_a_failed_check_says_its_exit_and_its_words() {
    let text = |code, output: &[u8]| match outcome(code, output) {
        Err(error) => error.to_string(),
        Ok(installed) => panic!("the check answered {installed}"),
    };
    let wsl = text(Some(255), b"\x1b[31mWsl/Service/E_INVALIDARG\x1b[0m\r\n");
    assert!(wsl.contains("255"), "{wsl}");
    assert!(wsl.contains("E_INVALIDARG"), "{wsl}");
    assert!(!wsl.chars().any(char::is_control), "{wsl:?}");
    let silent = text(None, b"");
    assert!(silent.contains("(a signal)"), "{silent}");
    assert!(text(Some(1), &[b'x'; 16_384]).chars().count() < 300);
}

#[test]
fn a_finished_check_answers_past_a_login_shells_greeting() -> Result<()> {
    assert!(outcome(Some(0), b"installed\0")?);
    assert!(outcome(Some(0), b"Welcome!\ninstalled\0")?);
    assert!(!outcome(Some(0), b"")?);
    assert!(!outcome(Some(0), b"Welcome!\n")?);
    Ok(())
}

/// Runs `script` where `home` has the host's only core.
fn on_host(script: &str, home: &Path) -> Result<(Option<i32>, String)> {
    let output = Command::new("/bin/sh")
        .args(["-c", script])
        .env_clear()
        .env("HOME", home)
        .env("SHELL", "")
        .env("PATH", "/usr/bin:/bin")
        .output()?;
    let text = String::from_utf8_lossy(&output.stdout).into_owned();
    Ok((output.status.code(), text))
}

#[test]
fn issue_817_a_host_with_only_herdr_core_is_found_and_dialed() -> Result<()> {
    let home = std::env::temp_dir().join(format!("yh{:x}", std::process::id()));
    let _ = std::fs::remove_dir_all(&home);
    std::fs::create_dir_all(home.join(".local/bin"))?;
    let core = home.join(".local/bin/herdr-core");
    std::fs::write(&core, "#!/bin/sh\necho \"$@\"\n")?;
    std::fs::set_permissions(&core, std::fs::Permissions::from_mode(0o755))?;
    let connect = remote_core::connect_script("default")?;
    let dialed = on_host(&connect, &home)?;
    let found = on_host(&remote_core::installed_script(), &home)?;
    std::fs::remove_dir_all(&home)?;
    assert_eq!(dialed, (Some(0), "connect --session default\n".into()));
    assert_eq!(found, (Some(0), "installed\0".into()));
    Ok(())
}

/// Herdr 2 is offered whatever becomes of the check for Herdr 1; a host with
/// neither answer offers nothing.
#[test]
fn a_failed_check_for_herdr_1_does_not_hide_herdr_2() -> Result<()> {
    let both = |herdr2: Option<bool>, herdr1: Option<bool>| {
        let answer = |found: Option<bool>| found.ok_or_else(|| refused(Some(255), b"away"));
        found_by(answer(herdr2), || answer(herdr1))
    };
    let found = |herdr1, herdr2| Found { herdr1, herdr2 };
    assert_eq!(both(Some(true), None)?, found(false, true));
    assert_eq!(both(Some(false), Some(true))?, found(true, false));
    assert_eq!(both(Some(false), Some(false))?, Found::default());
    assert!(both(Some(false), None).is_err());
    assert!(both(None, Some(true)).is_err());
    Ok(())
}
