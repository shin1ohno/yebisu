use super::{SessionInfo, SessionList, discovery::script, record_discovery};

const LIVE: &[u8] = br#"["external",["c0ffee",[{"address":"t1","state":"live","name":"agent 1","status":{"state":"working","title":"First"}}]]]"#;

fn poll(list: &SessionList, output: Option<&[u8]>) -> crate::Result<bool> {
    record_discovery(list, None, "test-host", output)
}

fn external(list: &SessionList) -> SessionInfo {
    let lists = list
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    lists
        .discovery
        .rows
        .iter()
        .flatten()
        .find(|row| row.name == "external")
        .cloned()
        .unwrap_or_else(|| panic!("external session must still be listed"))
}

#[test]
fn discovery_launches_python_in_isolated_mode_with_the_script_on_stdin() {
    for (follow, arguments) in [(false, ""), (true, " follow 3<&0")] {
        let script = script(follow);
        assert!(script.contains(&format!(
            "\n    exec \"$yebisu_python\" -I -{arguments} <<'YEBISU_CORE_DISCOVERY'\n"
        )));
        assert!(script.contains(concat!(
            "\n",
            include_str!("../shell/herdr2_frame/discover.py"),
            "\nYEBISU_CORE_DISCOVERY\n"
        )));
    }
}

/// A core lists the terminals of the machines it added too; only its own
/// live ones get a tab unasked.
#[test]
fn another_machines_terminal_gets_no_tab_of_its_own() -> crate::Result<()> {
    let list = SessionList::default();
    let output = br#"["external",["c0ffee",[{"address":"t1","state":"live"},{"address":"box/t7","state":"live","status":{"state":"blocked"}}]]]"#;
    assert!(poll(&list, Some(output))?);
    let tabs = external(&list)
        .tabs
        .into_iter()
        .map(|tab| tab.panes)
        .collect::<Vec<_>>();
    assert_eq!(tabs, [["t1"]]);
    Ok(())
}

#[test]
fn one_discovery_failure_keeps_confirmed_external_sessions() -> crate::Result<()> {
    let list = SessionList::default();
    assert!(poll(&list, Some(LIVE))?);
    let before = external(&list);
    assert!(before.confirmed);
    assert_eq!(before.core_id.as_deref(), Some("c0ffee"));
    assert_eq!(before.statuses.len(), 1);
    assert!(!poll(&list, None)?);
    assert_eq!(external(&list), before);
    Ok(())
}

#[test]
fn two_consecutive_discovery_failures_mark_external_sessions_unconfirmed() -> crate::Result<()> {
    let list = SessionList::default();
    poll(&list, Some(LIVE))?;
    let before = external(&list);
    assert_eq!(before.tabs.len(), 1);
    poll(&list, None)?;
    assert!(poll(&list, None)?);
    let after = external(&list);
    assert!(!after.confirmed);
    assert!(after.core_id.is_none());
    assert!(after.statuses.is_empty());
    assert_eq!(after.tabs, before.tabs);
    assert!(!poll(&list, None)?);
    Ok(())
}

#[test]
fn successful_discovery_restores_confirmation_and_resets_the_failure_streak() -> crate::Result<()> {
    let list = SessionList::default();
    poll(&list, Some(LIVE))?;
    let before = external(&list);
    poll(&list, None)?;
    poll(&list, None)?;
    assert!(poll(&list, Some(LIVE))?);
    assert_eq!(external(&list), before);
    assert!(!poll(&list, None)?);
    assert_eq!(external(&list), before);
    Ok(())
}

#[test]
fn successful_empty_discovery_removes_external_only_sessions() -> crate::Result<()> {
    let list = SessionList::default();
    poll(&list, Some(LIVE))?;
    assert!(poll(&list, Some(b"\"end\"\n"))?);
    let lists = list
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    assert_eq!(lists.discovery.rows.as_deref(), Some([].as_slice()));
    Ok(())
}

/// Runs `script` (what a host is sent) with `home` as the host's home.
fn on_host(script: &str, home: &std::path::Path, path: &str) -> std::process::Output {
    std::process::Command::new("/bin/sh")
        .args(["-c", script])
        .env_clear()
        .env("HOME", home)
        .env("SHELL", "")
        .env("PATH", path)
        .output()
        .unwrap_or_else(|e| panic!("sh: {e}"))
}

struct Home(std::path::PathBuf);

impl Home {
    fn new(name: &str) -> crate::Result<Self> {
        let home = std::env::temp_dir().join(format!("yd{:x}{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        std::fs::create_dir_all(&home)?;
        Ok(Self(home))
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn issue_1618_a_host_with_too_many_spaces_loses_none_of_them() -> crate::Result<()> {
    use super::store;
    let home = Home::new("many")?;
    let state = home.0.join(".local/state/herdr-core");
    for index in 0..3500 {
        std::fs::create_dir_all(state.join(format!("s{index:04}")))?;
    }
    let root = home.0.join("app");
    store::save_workspace(
        Some(&root),
        "test-host",
        "s3499",
        &store::Workspace::default(),
    )?;
    let output = on_host(&script(false), &home.0, "/usr/bin:/bin");
    assert!(output.status.success());
    assert!(output.stdout.len() <= 48_000, "over the client's own limit");
    assert!(
        output.stdout.ends_with(b"\n\"cut\"\n"),
        "no sign of the cut"
    );
    let list = SessionList::default();
    for _ in 0..2 {
        record_discovery(&list, Some(&root), "test-host", Some(&output.stdout))?;
        let kept = list
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .discovery
            .rows
            .iter()
            .flatten()
            .any(|row| row.name == "s3499" && !row.confirmed);
        assert!(kept, "the space that was not listed left the sidebar");
        assert_eq!(store::sessions(Some(&root), "test-host")?, ["s3499"]);
    }
    Ok(())
}

#[test]
fn issue_1618_a_whole_list_says_that_it_is_whole() -> crate::Result<()> {
    let home = Home::new("few")?;
    std::fs::create_dir_all(home.0.join(".local/state/herdr-core/one"))?;
    let output = on_host(&script(false), &home.0, "/usr/bin:/bin");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "\n\"begin\"\n[\"one\", null]\n\"end\"\n"
    );
    // The names-only list of a host without python3.
    let output = on_host(&script(false), &home.0, "/nonexistent");
    assert_eq!(output.stdout, b"\0one\0\0");
    Ok(())
}

/// The launch asks the same list before it calls a space gone.
#[test]
fn issue_1618_a_cut_list_never_calls_the_space_to_reopen_gone() {
    use super::poll::find_spaces;
    let cut = b"[\"a\",null]\n\"cut\"\n";
    assert!(find_spaces(cut, Some("b")).is_err());
    assert!(find_spaces(cut, Some("a")).is_ok_and(|names| names.contains("a")));
    assert!(find_spaces(b"", None).is_err());
    let whole = b"[\"a\",null]\n\"end\"\n";
    assert!(find_spaces(whole, Some("b")).is_ok_and(|names| !names.contains("b")));
}

/// The person's startup file moves Herdr's state: the list looks there too.
#[test]
fn issue_720_spaces_are_found_where_the_login_shell_keeps_them() -> crate::Result<()> {
    let home = Home::new("xdg")?;
    std::fs::create_dir_all(home.0.join("state/herdr-core/work"))?;
    std::fs::write(
        home.0.join(".profile"),
        "echo hello\nexport XDG_STATE_HOME=\"$HOME/state\"\n",
    )?;
    // With python3, and the names-only list without it.
    for (python, list) in [
        (true, &b"\n\"begin\"\n[\"work\", null]\n\"end\"\n"[..]),
        (false, b"\0work\0\0"),
    ] {
        let mut shell = std::process::Command::new("/bin/sh");
        let mut program = script(false);
        if !python {
            program = program.replace("command -v python3", "false");
        }
        let output = shell
            .args(["-c", &program])
            .env_clear()
            .env("HOME", &home.0)
            .env("SHELL", "/bin/sh")
            .env("PATH", "/usr/bin:/bin")
            .output()?;
        assert_eq!(
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(list)
        );
    }
    Ok(())
}

/// herdr-app#1441: asking a host what runs starts nothing. The host has
/// Herdr 2 installed and a space whose server is stopped; the question never
/// calls the program, whose `ls` and `connect` would start the server.
#[test]
fn issue_1441_asking_a_host_never_starts_a_stopped_server() -> crate::Result<()> {
    use std::os::unix::fs::PermissionsExt as _;
    let home = Home::new("stopped")?;
    std::fs::create_dir_all(home.0.join(".local/state/herdr-core/one"))?;
    let bin = home.0.join(".local/bin");
    std::fs::create_dir_all(&bin)?;
    let called = home.0.join("called");
    for name in ["hc", "herdr-core"] {
        let program = bin.join(name);
        std::fs::write(
            &program,
            format!("#!/bin/sh\necho \"$0 $*\" >> '{}'\n", called.display()),
        )?;
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755))?;
    }
    let path = format!("{}:/usr/bin:/bin", bin.display());
    // With python3, and the names-only list without it.
    for program in [
        script(false),
        script(false).replace("command -v python3", "false"),
    ] {
        let output = on_host(&program, &home.0, &path);
        assert!(output.status.success());
        assert!(crate::core::running_spaces(&output.stdout).is_empty());
        assert!(crate::core::listed_spaces(&output.stdout).contains("one"));
        let calls = std::fs::read_to_string(&called).unwrap_or_default();
        assert_eq!(calls, "", "the question ran Herdr 2");
    }
    Ok(())
}
