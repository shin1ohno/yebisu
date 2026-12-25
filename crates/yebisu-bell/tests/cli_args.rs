//! What may be typed after `yebisu-bell`, and what is refused.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use yebisu_bell::cli::{Change, Command, HELP, Hooks, Moment, parse};

fn words(line: &str) -> Vec<OsString> {
    line.split_whitespace().map(OsString::from).collect()
}

#[test]
fn every_command_of_the_document_is_understood() {
    let address = Some("https://10.0.0.1:7444".to_owned());
    let since = |hour, minute| Command::Report {
        since: Some(Moment {
            year: 2026,
            month: 12,
            day: 31,
            hour,
            minute,
        }),
    };
    for (line, command) in [
        ("", Command::Help),
        ("--help", Command::Help),
        ("status --help", Command::Help),
        ("--version", Command::Version),
        ("serve", Command::Serve),
        ("service install", Command::Service(Change::Install)),
        ("service uninstall", Command::Service(Change::Uninstall)),
        (
            "hooks install",
            Command::Hooks(Hooks::Change(Change::Install)),
        ),
        (
            "hooks uninstall",
            Command::Hooks(Hooks::Change(Change::Uninstall)),
        ),
        ("hooks status", Command::Hooks(Hooks::Status)),
        ("pair", Command::Pair { address: None }),
        (
            "pair --address https://10.0.0.1:7444",
            Command::Pair {
                address: address.clone(),
            },
        ),
        (
            "--address=https://10.0.0.1:7444 pair",
            Command::Pair { address },
        ),
        ("devices", Command::Devices),
        (
            "revoke abc",
            Command::Revoke {
                device: "abc".into(),
            },
        ),
        ("link new", Command::LinkNew),
        ("join abc", Command::Join { code: "abc".into() }),
        ("apns check", Command::ApnsCheck),
        ("ask-test", Command::AskTest),
        ("status", Command::Status),
        ("report", Command::Report { since: None }),
        ("report --since 2026-12-31", since(0, 0)),
        ("report --since=2026-12-31T18:30", since(18, 30)),
    ] {
        let parsed = parse(words(line)).unwrap();
        assert_eq!(
            (parsed.command, parsed.json),
            (command.clone(), false),
            "{line}"
        );
        if !matches!(command, Command::Serve | Command::Help | Command::Version) {
            assert!(
                parse(words(&format!("{line} --json"))).unwrap().json,
                "{line}"
            );
        }
    }
}

#[test]
fn what_would_be_misunderstood_is_refused() {
    for line in [
        "serv",
        "serve now",
        "serve --json",
        "service",
        "service start",
        "hooks",
        "revoke",
        "revoke a b",
        "join",
        "status --verbose",
        "status -x",
        "status --json=yes",
        "status --since 2026-12-31",
        "devices --address https://x",
        "pair --address",
        "pair --address=",
        "report --since",
        "report --since yesterday",
        "report --since 2026-13-01",
        "report --since 2026-12-32",
        "report --since 2026-1-1",
        "report --since 2026-12-31T24:00",
        "report --since 2026-12-31-01",
        "report --since +026-12-31",
    ] {
        assert!(parse(words(line)).is_err(), "{line}");
    }
    // A code is a secret, so the refusal does not repeat it.
    let wrong = parse(words("jion https://h/pair#t=SECRET")).unwrap_err();
    assert!(!wrong.contains("SECRET"));
}

#[test]
fn the_help_names_every_command() {
    for command in [
        "serve",
        "service",
        "hooks",
        "pair",
        "devices",
        "revoke",
        "link new",
        "join",
        "apns check",
        "ask-test",
        "status",
        "report",
        "--json",
        "--since",
    ] {
        assert!(HELP.contains(command), "{command}");
    }
}
