//! Everything that reads the program's free-form output.

#![allow(clippy::unwrap_used, clippy::expect_used)]

use serde_json::json;
use yebisu_bell_trial::cases::{self, CASES};
use yebisu_bell_trial::pairing::{find_code, find_digits};
use yebisu_bell_trial::prompts::{Heard, hear};
use yebisu_bell_trial::schedule::Schedule;
use yebisu_bell_trial::wire::frame::{b64, hex};

#[test]
fn pairing_code() {
    let pin = [7; 32];
    for text in [
        format!(
            "{{\"url\":\"https://10.0.0.1:7444/pair#t=abc-_9&fp={}\"}}\n",
            b64(&pin)
        ),
        format!(
            "Scan this:\nhttps://host:1/pair#fp={}&t=abc-_9 \n",
            hex(&pin)
        ),
        format!("https://host:1/pair#t=abc-_9\\u0026fp={}\"", hex(&pin)),
    ] {
        assert_eq!(find_code(&text), Some(("abc-_9".to_owned(), pin)), "{text}");
    }
    // Half a line may still grow.
    assert_eq!(
        find_code(&format!("https://h/pair#t=a&fp={}", hex(&pin))),
        None
    );
    assert_eq!(find_code("https://h/pair#t=a&fp=short \n"), None);
    assert_eq!(find_code("no code"), None);
}

#[test]
fn six_digits() {
    let found = Some("012345".to_owned());
    for text in [
        "{\"digits\":\"012345\"}\n",
        "Same digits? 012 345 [y/N]",
        "phone 7444 shows 012345\n",
    ] {
        assert_eq!(find_digits(text), found, "{text}");
    }
    for text in ["", "12345\n", "1234567\n", "012345abc\n", "01 2345\n"] {
        assert_eq!(find_digits(text), None, "{text}");
    }
}

#[test]
fn hook_output() {
    let decision = |value: serde_json::Value| {
        json!({ "hookSpecificOutput": {
            "hookEventName": "PermissionRequest", "decision": value
        } })
        .to_string()
    };
    assert_eq!(hear(""), Heard::Nothing);
    assert_eq!(hear("\n"), Heard::Nothing);
    let Heard::Decision(allow) = hear(&decision(json!({ "behavior": "allow" }))) else {
        panic!("a decision");
    };
    assert!(allow.allow && allow.updated_input.is_none());
    let twice = decision(json!({ "behavior": "allow" })).repeat(2);
    for garbage in [
        "allow",
        "{}",
        &decision(json!({ "behavior": "maybe" })),
        &twice,
    ] {
        assert!(matches!(hear(garbage), Heard::Garbage(_)), "{garbage}");
    }
}

#[test]
fn built_in_schedules_are_the_files() {
    let directory = concat!(env!("CARGO_MANIFEST_DIR"), "/cases");
    let mut files: Vec<String> = std::fs::read_dir(directory)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .map(|path| path.file_stem().unwrap().to_str().unwrap().to_owned())
        .collect();
    files.sort();
    let mut names: Vec<&str> = CASES.iter().map(|(name, _)| *name).collect();
    names.sort_unstable();
    assert_eq!(files, names);
    for schedule in cases::all().unwrap() {
        assert!(names.contains(&schedule.name.as_str()), "{}", schedule.name);
        assert!(!schedule.about.is_empty(), "{}", schedule.name);
    }
}

#[test]
fn a_schedule_with_a_typing_mistake_is_refused() {
    let schedule = |steps: &str| {
        let text = format!(
            "{{\"v\":1,\"name\":\"x\",\"devices\":[{{\"name\":\"phone\",\"kind\":\"phone\"}}],\
             \"steps\":[{steps}]}}"
        );
        Schedule::parse(&text, "x")
    };
    let ask = r#"{"do":"ask","question":"q1","prompt":{"tool":"bash","command":"x"}}"#;
    assert!(schedule(ask).is_ok());
    for wrong in [
        r#"{"do":"send","press":"p1"}"#.to_owned(),
        r#"{"do":"expire","question":"q1"}"#.to_owned(),
        r#"{"do":"hold","device":"tablet"}"#.to_owned(),
        r#"{"do":"ask","question":"q1","promt":{}}"#.to_owned(),
        format!("{ask},{ask}"),
        format!(r#"{ask},{{"do":"together","steps":[{{"do":"guess","count":1}}]}}"#),
    ] {
        assert!(schedule(&wrong).is_err(), "{wrong}");
    }
}

/// The list of broken programs in the README is the table the tests use.
#[test]
fn the_readme_lists_every_mutant() {
    let readme = include_str!("../README.md");
    let (_, rest) = readme.split_once("<!-- mutants -->\n").unwrap();
    let (list, _) = rest.split_once("<!-- /mutants -->").unwrap();
    let mut wanted = String::from("| Broken rule | Caught by | Finding |\n|---|---|---|\n");
    for mutant in yebisu_bell_trial::mutants::MUTANTS {
        wanted.push_str(&format!(
            "| `{}` | `{}` | {:?} `{}` |\n",
            mutant.name, mutant.case, mutant.severity, mutant.code
        ));
    }
    assert_eq!(list, wanted, "copy this into README.md:\n{wanted}");
}
