//! What may be typed after `yebisu-bell`, and what is refused.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::ffi::OsString;
use yebisu_bell::cli::{Change, Command, HELP, Hooks, Moment, parse};
use yebisu_bell_core::policy::{Policy, Risk};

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
        (
            "join abc",
            Command::Join {
                code: Some("abc".into()),
            },
        ),
        ("join -", Command::Join { code: None }),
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
        "-",
        "join - now",
        "revoke -x",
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

/// The commands in the help, each as somebody would type it.
fn commands() -> Vec<String> {
    let lines = HELP.lines().filter_map(|line| line.strip_prefix("  "));
    let named = lines.filter(|line| line.starts_with(|first: char| first.is_ascii_lowercase()));
    let mut commands = Vec::new();
    for line in named {
        // What it does follows after two spaces, or on the next line.
        let usage = line.split("  ").next().unwrap();
        let mut variants = vec![String::new()];
        for word in usage.split(' ') {
            if word.starts_with('[') || word.ends_with(']') {
                continue;
            }
            let choices: Vec<&str> = word.split('|').collect();
            variants = variants
                .iter()
                .flat_map(|start| choices.iter().map(move |word| format!("{start} {word}")))
                .collect();
        }
        commands.extend(variants);
    }
    commands
}

/// An agent may ask for a command of this program, too. One that is added later
/// needs Face ID until somebody says here that it changes nothing.
#[test]
fn an_agent_needs_presence_for_every_command_that_changes_something() {
    let harmless = [
        " devices",
        " links",
        " hooks status",
        " apns check",
        " ask-test",
        " status",
        " report",
    ];
    let commands = commands();
    assert!(commands.len() >= 19, "{commands:?}");
    for expected in harmless
        .iter()
        .chain(&[" devices accept DEVICE", " service uninstall"])
    {
        assert!(commands.iter().any(|command| command == expected));
    }
    let policy = Policy::default();
    for command in commands {
        let risk = policy.command_risk(&format!("yebisu-bell{command}"));
        let expected = (!harmless.contains(&command.as_str())).then_some(Risk::Unguarded);
        assert_eq!(risk, expected, "{command}");
    }
}
