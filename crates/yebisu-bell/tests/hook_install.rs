//! The entries in Claude Code's settings: added, removed and described
//! without disturbing anything else in the file.

#![allow(clippy::unwrap_used, clippy::expect_used)]

mod hook_support;

use hook_support::{Daemon, State, question};
use serde_json::{Value, json};
use std::{
    io::Write as _,
    os::unix::fs::{PermissionsExt as _, symlink},
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use yebisu_bell::{
    Error,
    hooks_install::{Hooks, Outcome, State as Entry},
};

const EVENTS: [&str; 8] = [
    "PermissionRequest",
    "PostToolUse",
    "PostToolUseFailure",
    "UserPromptSubmit",
    "Stop",
    "SubagentStop",
    "SessionEnd",
    "Interrupt",
];

fn hooks(directory: &State) -> Hooks {
    hooks_of(directory, &hook_support::program())
}

fn hooks_of(directory: &State, program: &Path) -> Hooks {
    Hooks::new(directory.path(), program, Path::new("/state/yebisu-bell")).unwrap()
}

fn settings(directory: &State) -> PathBuf {
    directory.path().join("settings.json")
}

fn write(directory: &State, text: &str) {
    std::fs::write(settings(directory), text).unwrap();
}

fn read(directory: &State) -> String {
    std::fs::read_to_string(settings(directory)).unwrap()
}

#[test]
fn a_new_file_has_exactly_these_entries() {
    let directory = State::new();
    let hooks = hooks_of(&directory, Path::new("/opt/it's here/yebisu-bell"));
    assert_eq!(hooks.install().unwrap(), Outcome::Changed { backup: None });
    let command = r"test -x '/opt/it'\''s here/yebisu-bell' || exit 0; exec '/opt/it'\''s here/yebisu-bell' hook claude --state '/state/yebisu-bell' 2>/dev/null # yebisu-bell";
    let quiet = json!({"type": "command", "command": command, "async": true});
    let question = json!({"type": "command", "command": command, "timeout": 86400});
    let written: Value = serde_json::from_str(&read(&directory)).unwrap();
    assert_eq!(
        written,
        json!({"hooks": {
            "PermissionRequest": [{"matcher": "*", "hooks": [question]}],
            "PostToolUse": [{"matcher": "*", "hooks": [quiet]}],
            "PostToolUseFailure": [{"matcher": "*", "hooks": [quiet]}],
            "UserPromptSubmit": [{"hooks": [quiet]}],
            "Stop": [{"hooks": [quiet]}],
            "SubagentStop": [{"hooks": [quiet]}],
            "SessionEnd": [{"hooks": [quiet]}],
            "Interrupt": [{"hooks": [quiet]}],
        }})
    );
    let start = "{\n  \"hooks\": {\n    \"PermissionRequest\": [\n      {\n        \"matcher\": \"*\",\n        \"hooks\": [\n          {\n            \"type\": \"command\",\n";
    assert!(read(&directory).starts_with(start), "{}", read(&directory));
    assert!(read(&directory).ends_with("\n  }\n}\n"));
    let mode = std::fs::metadata(settings(&directory))
        .unwrap()
        .permissions();
    assert_eq!(mode.mode() & 0o777, 0o600);

    assert_eq!(hooks.install().unwrap(), Outcome::Unchanged);
    assert_eq!(
        hooks.uninstall().unwrap(),
        Outcome::Changed {
            backup: Some(directory.path().join("settings.json.before-yebisu-bell")),
        }
    );
    assert_eq!(read(&directory), "{}\n");
    assert_eq!(hooks.uninstall().unwrap(), Outcome::Unchanged);
}

/// Files as people and programs leave them. Removing only ever deletes text, so
/// getting the original back shows that installing only inserted some.
#[test]
fn everything_else_keeps_its_bytes() {
    let herdr = r#"{"type": "command", "command": "bash '/home/u/.claude/hooks/herdr-agent-state.sh'", "timeout": 10}"#;
    let cases = [
        "{}".to_owned(),
        "{ }\n".to_owned(),
        r#"{"model":"opus","n":1.50e3}"#.to_owned(),
        "{\n\t\"z\": 1,\n\t\"a\": [1,2 , 3],\n\t\"model\": \"opus \\u3042 \\\"}{\\\"\"\n}\n".to_owned(),
        "{\r\n    \"env\": {\"A\": \"1\"},\r\n    \"permissions\": {\r\n        \"allow\": []\r\n    }\r\n}\r\n".to_owned(),
        format!("{{\n  \"hooks\": {{\n    \"Stop\": [{{\"hooks\": [{herdr}]}}],\n    \"PreToolUse\": [\n      {{ \"matcher\": \"Bash\", \"hooks\": [ {herdr} ] }}\n    ]\n  }},\n  \"after\": true\n}}"),
        format!("{{\"hooks\":{{\"PermissionRequest\":[{{\"matcher\":\"Bash\",\"hooks\":[{herdr}]}}]}},\"x\":{{}}}}"),
        "{\n  \"hooks\": {\n    \"SessionEnd\": [\n      {\n        \"hooks\": [\n          {\"type\": \"command\", \"command\": \"echo '# yebisu-bell' > /dev/null\"}\n        ]\n      }\n    ]\n  }\n}\n".to_owned(),
        // Not indented the usual way.
        "{\n\"a\": 1,\n        \"b\": {\n  \"hooks\": 3 }\n}\n".to_owned(),
    ];
    for original in cases {
        let directory = State::new();
        write(&directory, &original);
        let hooks = hooks(&directory);
        let backup = directory.path().join("settings.json.before-yebisu-bell");
        let changed = Outcome::Changed {
            backup: Some(backup.clone()),
        };
        assert_eq!(hooks.install().unwrap(), changed);
        let installed = read(&directory);
        let status = hooks.status().unwrap();
        assert!(
            status.complete() && status.working(),
            "{status}\n{installed}"
        );
        assert_eq!(hooks.install().unwrap(), Outcome::Unchanged);
        assert_eq!(read(&directory), installed);

        assert_eq!(hooks.uninstall().unwrap(), changed);
        let expected = if original == "{ }\n" {
            "{}\n"
        } else {
            &original
        };
        assert_eq!(read(&directory), expected);
        assert_eq!(std::fs::read_to_string(&backup).unwrap(), original);
    }
}

#[test]
fn entries_of_an_older_version_are_replaced() {
    let directory = State::new();
    write(&directory, "{\n  \"model\": \"opus\"\n}\n");
    let old = hooks_of(&directory, Path::new("/old/place/yebisu-bell"));
    old.install().unwrap();
    // The owner put a hook of their own into our group and one after ours, and
    // an older version used an event that is not used any more.
    let own = r#"{"type": "command", "command": "say done"}"#;
    let text = read(&directory)
        .replacen("\"hooks\": [\n          {", &format!("\"hooks\": [\n          {own},\n          {{"), 1)
        .replacen(
            "\"Stop\": [",
            &format!("\"Notification\": [{{\"hooks\": [{own}, {{\"command\": \"x # yebisu-bell\"}}]}}],\n    \"Stop\": ["),
            1,
        );
    write(&directory, &text);

    let hooks = hooks(&directory);
    let status = hooks.status().unwrap();
    assert_eq!(status.strays, 1);
    assert!(
        status
            .events
            .iter()
            .all(|(_, entry)| *entry == Entry::Outdated)
    );
    hooks.install().unwrap();
    let status = hooks.status().unwrap();
    assert!(status.complete(), "{status}\n{}", read(&directory));
    assert!(!read(&directory).contains("/old/place"));
    assert_eq!(read(&directory).matches("say done").count(), 2);

    hooks.uninstall().unwrap();
    let left: Value = serde_json::from_str(&read(&directory)).unwrap();
    let own: Value = serde_json::from_str(own).unwrap();
    let expected = json!({"model": "opus", "hooks": {
        "PermissionRequest": [{"matcher": "*", "hooks": [own]}],
        "Notification": [{"hooks": [own]}],
    }});
    assert_eq!(left, expected);
}

#[test]
fn status_says_what_is_there() {
    let directory = State::new();
    let hooks = hooks(&directory);
    let status = hooks.status().unwrap();
    let missing: Vec<_> = EVENTS.map(|event| (event, Entry::Missing)).into();
    assert_eq!(status.events, missing);
    assert!(status.program_found && !status.complete());
    assert!(!settings(&directory).exists(), "asking must not write");

    hooks.install().unwrap();
    let broken = read(&directory).replacen("86400", "5", 1).replacen(
        "{\n  \"hooks\"",
        "{\n  \"disableAllHooks\": true,\n  \"hooks\"",
        1,
    );
    write(&directory, &broken);
    let status = hooks.status().unwrap();
    assert_eq!(status.events[0], ("PermissionRequest", Entry::Outdated));
    assert_eq!(status.events[1], ("PostToolUse", Entry::Installed));
    assert!(status.hooks_disabled && !status.working());
    let shown = status.to_string();
    assert!(
        shown.contains("outdated  PermissionRequest\ninstalled PostToolUse\n"),
        "{shown}"
    );
    assert!(shown.contains("disableAllHooks"));

    let gone = hooks_of(&directory, Path::new("/nowhere/yebisu-bell"));
    assert!(!gone.status().unwrap().program_found);
}

#[test]
fn a_file_that_is_not_understood_is_left_alone() {
    let twice = r#"{"hooks": {}, "hooks": {"Stop": []}}"#;
    for text in [
        "",
        "// mine\n{}",
        "{\"a\": 1,}",
        "\u{feff}{}",
        "[]",
        "null",
        r#"{"hooks": []}"#,
        r#"{"hooks": {"Stop": {}}}"#,
        r#"{"hooks": {"Stop": [], "Stop": []}}"#,
        twice,
    ] {
        let directory = State::new();
        write(&directory, text);
        let hooks = hooks(&directory);
        for refused in [
            hooks.install().unwrap_err(),
            hooks.uninstall().unwrap_err(),
            hooks.status().unwrap_err(),
        ] {
            assert!(
                matches!(refused, Error::Settings { .. }),
                "{text}: {refused}"
            );
        }
        assert_eq!(read(&directory), text);
        assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 1);
    }
    let directory = State::new();
    std::fs::write(settings(&directory), b"{\"a\": \"\xff\"}").unwrap();
    assert!(hooks(&directory).install().is_err());
}

#[test]
fn links_and_modes_survive() {
    let (directory, dotfiles) = (State::new(), State::new());
    let target = dotfiles.path().join("claude.json");
    std::fs::write(&target, "{}\n").unwrap();
    std::fs::set_permissions(&target, std::fs::Permissions::from_mode(0o640)).unwrap();
    symlink(&target, settings(&directory)).unwrap();
    let hooks = hooks(&directory);
    hooks.install().unwrap();
    assert!(
        std::fs::symlink_metadata(settings(&directory))
            .unwrap()
            .is_symlink()
    );
    let changed = std::fs::metadata(&target).unwrap();
    assert_eq!(changed.permissions().mode() & 0o777, 0o640);
    assert!(hooks.status().unwrap().complete());
    // No draft is left in either place.
    assert_eq!(std::fs::read_dir(dotfiles.path()).unwrap().count(), 1);
    assert_eq!(std::fs::read_dir(directory.path()).unwrap().count(), 2);
}

/// Runs an installed command the way Claude Code does.
fn run(command: &str, input: &Value) -> std::process::Output {
    let mut shell = Command::new("sh")
        .env_clear()
        .args(["-c", command])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let _ = shell
        .stdin
        .take()
        .unwrap()
        .write_all(input.to_string().as_bytes());
    shell.wait_with_output().unwrap()
}

#[test]
fn the_installed_command_works_and_a_removed_program_is_silent() {
    let (directory, state) = (State::new(), State::new());
    let command = |program: &Path| -> String {
        let hooks = Hooks::new(directory.path(), program, state.path()).unwrap();
        hooks.install().unwrap();
        let written: Value = serde_json::from_str(&read(&directory)).unwrap();
        let handler = &written["hooks"]["PermissionRequest"][0]["hooks"][0];
        handler["command"].as_str().unwrap().to_owned()
    };
    let working = command(&hook_support::program());
    let mut daemon = Daemon::start(state.path());
    let answer = std::thread::spawn(move || run(&working, &question("ls")));
    assert_eq!(daemon.line(), "asked 1 once ls");
    daemon.tell("answer 1 c1");
    let output = answer.join().unwrap();
    assert!(output.status.success());
    assert!(output.stdout.starts_with(b"{\"hookSpecificOutput\""));

    // Removed, and present but not a program.
    let broken = state.path().join("yebisu-bell");
    std::fs::write(&broken, "\u{7f}ELF nonsense").unwrap();
    std::fs::set_permissions(&broken, std::fs::Permissions::from_mode(0o700)).unwrap();
    for program in [Path::new("/nowhere/yebisu-bell"), &broken] {
        let output = run(&command(program), &question("ls"));
        assert!(
            output.stdout.is_empty() && output.stderr.is_empty(),
            "{output:?}"
        );
        assert_eq!(output.status.success(), program != broken);
    }
}
