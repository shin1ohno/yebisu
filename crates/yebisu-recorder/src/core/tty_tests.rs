use super::*;
use std::time::{SystemTime, UNIX_EPOCH};

fn now() -> Moment {
    let since = SystemTime::now().duration_since(UNIX_EPOCH);
    Moment(since.map_or(0, |since| since.as_millis() as u64))
}

#[cfg(target_os = "linux")]
fn ok<T, E: std::fmt::Display>(result: Result<T, E>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

#[cfg(target_os = "linux")]
fn made_at(pid: u32) -> u64 {
    made(pid).map_or(0, |at| at.0)
}

#[test]
fn a_process_without_a_terminal_proves_nothing() {
    let now = now();
    assert!(!is_still(0, now, now) && made(0).is_none());
    // This test's own output may be a terminal, and it was just written to.
    println!("a line");
    assert!(!is_still(std::process::id(), Moment(1000), now));
}

#[cfg(target_os = "linux")]
#[test]
fn only_a_terminal_that_was_written_to_long_ago_is_still() {
    use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
    use std::{
        fs::OpenOptions,
        io::Write,
        process::{Command, Stdio},
    };
    let ours = ok(openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY));
    ok(grantpt(&ours));
    ok(unlockpt(&ours));
    let name = ok(ptsname(&ours, Vec::new()));
    let name = name.to_string_lossy().into_owned();
    let mut options = OpenOptions::new();
    let mut theirs = ok(options.read(true).write(true).open(&name));
    let mut command = Command::new("sleep");
    command.arg("60").stdin(ok(theirs.try_clone()));
    // The terminal this test runs in is another one, and is written to.
    command.stdout(Stdio::null()).stderr(Stdio::null());
    let mut child = ok(command.spawn());
    // The device was made in this step of eight seconds.
    let made = now();
    let later = |seconds: u64| Moment(made.0 + seconds * 1000);
    let still = |since| is_still(child.id(), since, later(100));
    let (before, same) = (still(Moment(made.0 - 17_000)), still(later(7)));
    let after = still(later(17));
    let device = made_at(child.id());
    let set_back = is_still(child.id(), later(17), made);
    // A write in a later step shows; the kernel's own clock decides.
    std::thread::sleep(std::time::Duration::from_secs(17));
    let quiet = now();
    let unwritten = is_still(child.id(), quiet, now());
    ok(theirs.write_all(b"x"));
    let written = is_still(child.id(), quiet, now());
    ok(child.kill());
    ok(child.wait());
    // The kernel's clock for files ticks some milliseconds behind.
    assert!(
        device <= made.0 && device + 100 >= made.0,
        "{device} {made:?}"
    );
    assert!(!before && !same && !set_back, "{before} {same} {set_back}");
    assert!(
        after && unwritten && !written,
        "{after} {unwritten} {written}"
    );
}

#[test]
fn a_process_says_itself_where_its_settings_are() {
    let mut command = std::process::Command::new("sleep");
    command.arg("60").env_clear().env("HOME", "/somewhere");
    let config = |command: &mut std::process::Command| {
        let mut child = command.spawn().unwrap_or_else(|e| panic!("{e}"));
        // `spawn` returns while the kernel still loads the program, and until that is
        // done its environment reads as empty.
        let found = (0..500).find_map(|_| {
            core_config(child.id()).or_else(|| {
                std::thread::sleep(std::time::Duration::from_millis(10));
                None
            })
        });
        child.kill().unwrap_or_else(|e| panic!("{e}"));
        child.wait().unwrap_or_else(|e| panic!("{e}"));
        found
    };
    if cfg!(target_os = "linux") {
        let at_home = PathBuf::from("/somewhere/.config/herdr-core/config.toml");
        assert_eq!(config(command.env("PATH", "/usr/bin:/bin")), Some(at_home));
        let own = PathBuf::from("/own/herdr-core/config.toml");
        assert_eq!(config(command.env("XDG_CONFIG_HOME", "/own")), Some(own));
    }
    assert_eq!(core_config(0), None);
}

#[cfg(target_os = "linux")]
#[test]
fn old_kernels_are_not_taken_at_their_word() {
    let known = ["6.5.0", "6.18.44-fc-v5705", "7.0-rc1"];
    assert!(known.into_iter().all(notes_all_writes));
    let unknown = ["6.4.16", "5.15.0-91-generic", "", "six", "6"];
    assert!(!unknown.into_iter().any(notes_all_writes));
}

#[cfg(target_os = "linux")]
#[test]
fn a_program_is_silent_until_one_of_its_children_writes() {
    use std::process::{Child, Command, Stdio};
    let run = |script: &str| {
        let mut command = Command::new("sh");
        command.args(["-c", script]).stdout(Stdio::null());
        ok(command.stdin(Stdio::null()).spawn())
    };
    let end = |mut child: Child| {
        ok(child.kill());
        ok(child.wait());
    };
    std::thread::sleep(std::time::Duration::from_millis(10));
    let quiet = run("sleep 3; :");
    let itself = run("echo x; sleep 3; :");
    let living = run("(echo x; sleep 3; :) & sleep 3; :");
    let ended = run("(echo x); sleep 3; :");
    std::thread::sleep(std::time::Duration::from_millis(1000));
    let found = [&quiet, &itself, &living, &ended].map(|child| is_silent(child.id()));
    [quiet, itself, living, ended].into_iter().for_each(end);
    assert_eq!(found, [true, false, false, false]);
    assert!(!is_silent(0));
}
