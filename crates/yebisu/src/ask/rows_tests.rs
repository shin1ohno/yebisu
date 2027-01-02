//! What a card scrolls: everything, in lines, and nothing pushed out of
//! sight.
use super::*;
use crate::ask::{
    model::{Card, Look},
    test_support::{card, edit, permission, with_question},
};
use serde_json::{Value, json};

fn card_of(command: &str) -> Arc<Card> {
    card(&permission(1, command))
}

fn headings(card: &Card) -> Vec<Heading> {
    card.evidence
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Heading(heading) => Some(heading.clone()),
            _ => None,
        })
        .collect()
}

fn lines(card: &Card) -> Vec<(Tone, &str)> {
    card.evidence
        .rows
        .iter()
        .filter_map(|row| match row {
            Row::Line(line) => Some((line.tone, line.text.as_ref())),
            _ => None,
        })
        .collect()
}

#[test]
fn a_command_comes_first_and_the_agents_words_are_named() {
    let value = with_question(&permission(1, "npm ci && npm test"), |question| {
        question["agent_note"] = "just a test".into();
        question["context"] = "I fixed it".into();
        question["terminal_text"] = "Bash command\n 1. Yes".into();
        question["grants"] = json!(["network"]);
        question["extra"] = json!([["timeout", "600"]]);
    });
    let card = card(&value);
    assert_eq!(
        headings(&card),
        [
            Heading::Command,
            Heading::Grants,
            Heading::Extra("timeout".into()),
            Heading::AgentNote,
            Heading::Choice("Yes, and don't ask again for: npm test".into()),
            Heading::TerminalText,
            Heading::Context
        ]
    );
    let lines = lines(&card);
    assert_eq!(
        lines[..2],
        [(Tone::Code, "npm ci"), (Tone::Code, "  && npm test")]
    );
    // What Yes also allows is judged with the command.
    assert_eq!(card.evidence.judged, 1..7);
    assert_eq!(card.evidence.unseen(&[true; 3]), 2);
}

#[test]
fn a_diff_is_coloured_numbered_and_counted() {
    let value = edit(
        1,
        "/w/app/q.sql",
        &[(" ", "keep"), ("-", "-- drop"), ("+", "++ add")],
    );
    let card = card(&value);
    let (added, removed) = (1, 1);
    let path = "/w/app/q.sql".into();
    let note = "".into();
    let file = Heading::File {
        path,
        change: Change::Edit,
        added,
        removed,
        note,
    };
    assert_eq!(headings(&card)[0], file);
    // What looks like a diff's own header is content.
    assert_eq!(
        lines(&card)[..3],
        [
            (Tone::Code, "  keep"),
            (Tone::Remove, "- -- drop"),
            (Tone::Add, "+ ++ add")
        ]
    );
    let look = |path: &str, line| Look {
        path: path.into(),
        line,
        why: String::new(),
    };
    assert_eq!(card.evidence.place(&look("q.sql", 11)), Some(3));
    assert_eq!(card.evidence.place(&look("app/q.sql", 10)), Some(1));
    for elsewhere in [
        look("sql", 11),
        look("x.sql", 11),
        look("q.sql", 99),
        look("", 11),
    ] {
        assert_eq!(card.evidence.place(&elsewhere), None, "{elsewhere:?}");
    }
}

#[test]
fn lock_files_come_after_what_a_person_wrote() {
    let value = with_question(&edit(1, "/w/app/Cargo.lock", &[("+", "x")]), |question| {
        let mut second = question["files"][0].clone();
        second["path"] = "/w/app/src/main.rs".into();
        question["files"] = json!([question["files"][0], second]);
    });
    let card = card(&value);
    assert_eq!(headings(&card)[0], Heading::Files(2));
    assert_eq!(lines(&card)[0].1, "M /w/app/src/main.rs  +1 −0");
}

#[test]
fn a_plan_begins_with_its_headings() {
    let value = with_question(&permission(1, ""), |question| {
        question["kind"] = "plan".into();
        question["body"] = "# One\ntext\n```\n# no heading\n```\n## Two\nmore".into();
    });
    let card = card(&value);
    assert_eq!(headings(&card)[..2], [Heading::Outline, Heading::Plan]);
    assert_eq!(
        lines(&card)[..2],
        [(Tone::Prose, "# One"), (Tone::Prose, "## Two")]
    );
    assert_eq!(card.evidence.unseen(&[]), 7);
}

#[test]
fn blank_lines_are_counted_and_long_lines_go_on() {
    let hidden = card(&permission(1, &format!("ls{}rm -rf ~", "\n".repeat(500))));
    assert_eq!(hidden.evidence.judged, 1..4, "{:?}", hidden.evidence.rows);
    assert_eq!(hidden.evidence.rows[2], Row::Blank(499));
    let long = "x".repeat(ROW_CHARS * 2 + 5);
    let card = card(&permission(1, &long));
    let whole = lines(&card).into_iter().take(3);
    let whole = whole.map(|(_, text)| text).collect::<String>();
    assert_eq!(whole, long, "nothing is cut");
    assert!(matches!(&card.evidence.rows[2], Row::Line(line) if line.continued));
    let mut painted = vec![true; 3];
    assert_eq!(card.evidence.unseen(&painted), 1);
    painted.push(true);
    assert_eq!(card.evidence.unseen(&painted), 0);
    let command = card_of("a\nb\n\nc && d");
    assert_eq!(command.evidence.tail(), ["c".into(), "  && d".into()]);
}

#[test]
fn what_the_terminal_adds_is_found_between_the_call_and_its_choices() {
    let dialog = "\
Bash command

  npm run deploy -- \\
    --prod
  Deploy the site

  ⚠ Contains a backslash-newline that can hide arguments

  Do you want to proceed?
  ❯ 1. Yes
    2. No";
    let value = with_question(
        &permission(1, "npm run deploy -- \\\n  --prod"),
        |question| {
            question["agent_note"] = "Deploy the site".into();
            question["terminal_text"] = dialog.into();
        },
    );
    assert_eq!(
        card(&value).terminal_says,
        ["⚠ Contains a backslash-newline that can hide arguments"]
    );
    assert!(card(&value).risky());
    let plain = dialog.replace(
        "  ⚠ Contains a backslash-newline that can hide arguments\n",
        "",
    );
    let value = with_question(&value, |question| question["terminal_text"] = plain.into());
    assert!(card(&value).terminal_says.is_empty());
    assert!(!card(&value).risky());
    // A dialog about another command than the card's says all it says.
    let other = with_question(&value, |question| question["command"] = "make".into());
    assert_eq!(card(&other).terminal_says.len(), 4);
    let short = with_question(&permission(1, "ls"), |question| {
        question["terminal_text"] = "ls\nunusual\n1. Yes".into();
    });
    assert_eq!(card(&short).terminal_says, ["unusual"]);
    // An empty line of the command does not hide what comes before another.
    let lines = with_question(&permission(1, "make a\n\nmake b"), |question| {
        question["terminal_text"] = "make a\n\nmake b\nunusual\n\n1. Yes".into();
    });
    assert_eq!(card(&lines).terminal_says, ["unusual"]);
    // Older dialogs have no numbers.
    let unnumbered = with_question(&permission(1, "make"), |question| {
        question["terminal_text"] = "make\nunusual\nDo you want to run it?\n❯ Yes\n  No".into();
    });
    assert_eq!(card(&unnumbered).terminal_says, ["unusual"]);
}

#[test]
fn the_kind_of_a_question_is_its_first_command_word_or_its_path() {
    for (command, want) in [
        ("npm run test", "npm run"),
        ("NODE_ENV=test /usr/bin/npm test -- x", "npm test"),
        ("sudo rm -rf build", "rm"),
        ("cd /w && git push origin", "git push"),
        ("cd /w", "cd"),
        ("./scripts/x.sh a", "x.sh"),
        ("git --version", "git"),
    ] {
        assert_eq!(command_word(command).as_deref(), Some(want), "{command}");
    }
    for (path, want) in [
        ("/w/src/a.rs", "/w/src/*.rs"),
        ("Makefile", "Makefile"),
        ("/w/.env", "/w/.env"),
    ] {
        assert_eq!(path_glob(path).as_deref(), Some(want), "{path}");
    }
    let mut question = card(&permission(1, "git push")).question.clone();
    let bash = repeat("claude", &question).map(|repeat| repeat.key);
    assert_ne!(bash, repeat("codex", &question).map(|repeat| repeat.key));
    question.tool = "Shell".into();
    assert_ne!(bash, repeat("claude", &question).map(|repeat| repeat.key));
}

/// A numbered list in the command is not the list of choices, and words the
/// agent repeats are not the terminal's.
#[test]
fn the_terminals_warning_cannot_be_hidden() {
    const WARNING: &str = "A variable in this command can't be checked before it runs";
    let says = |command: &str, note: &str, dialog: &str| {
        let value = with_question(&permission(1, command), |question| {
            question["agent_note"] = note.into();
            question["terminal_text"] = dialog.into();
        });
        card(&value).terminal_says.clone()
    };
    let end = "\n\n Do you want to proceed?\n ❯ 1. Yes\n   2. No";
    let body = "gh pr create --body \"Changes:\n1. Fix the total\n2. Add a test\"";
    let dialog = format!(" Bash command\n Open it\n\n{body}\n\n {WARNING}{end}");
    assert_eq!(says(body, "Open it", &dialog), [WARNING]);
    for (command, note) in [
        ("echo $X", WARNING.to_owned()),
        ("echo $X", format!("Print it. {WARNING}")),
        (&format!("echo $X # {WARNING}"), "Print it".to_owned()),
        (&format!("echo $X\n# {WARNING}"), "Print it".to_owned()),
    ] {
        let before = format!(" Bash command\n {note}\n\n {command}\n\n {WARNING}{end}");
        let after = format!(" Bash command\n\n {command}\n {note}\n\n {WARNING}{end}");
        for dialog in [before, after] {
            assert_eq!(says(command, &note, &dialog), [WARNING], "{dialog}");
        }
    }
}

#[test]
fn the_kind_of_a_file_change_is_told() {
    let value = with_question(&edit(1, "/w/app/a", &[]), |question| {
        question["files"][0]["change"] = "delete".into();
        question["files"][0]["hunks"] = json!([]);
        let mut moved = question["files"][0].clone();
        moved["change"] = "move".into();
        question["files"] = json!([question["files"][0], moved]);
    });
    let card = card(&value);
    assert_eq!(lines(&card)[0].1, "D /w/app/a  +0 −0");
    let kinds = headings(&card)
        .into_iter()
        .filter_map(|heading| match heading {
            Heading::File { change, .. } => Some(change),
            _ => None,
        });
    assert_eq!(kinds.collect::<Vec<_>>(), [Change::Delete, Change::Move]);
    assert_eq!(card.evidence.unseen(&[]), 2, "their headings say it all");
    assert!(!card.flags.is_empty());
}

#[test]
fn the_card_says_what_nobody_told_it() {
    let said = |value: &Value| {
        let card = card(value);
        let rows = card.evidence.rows.iter().filter_map(|row| match row {
            Row::Said(said) => Some(*said),
            _ => None,
        });
        rows.collect::<Vec<_>>()
    };
    let plain = with_question(&permission(1, "make"), |question| {
        question["terminal_text"] = "".into();
    });
    assert_eq!(said(&plain), [Said::MayWarn, Said::MayOffer]);
    let read = with_question(&plain, |question| {
        question["terminal_text"] = "make\n1. Yes".into();
    });
    assert_eq!(said(&read), [Said::MayOffer]);
    let codex = crate::ask::test_support::with_card(&plain, |card| card["agent"] = "codex".into());
    let want = [Said::MayLeaveSandbox, Said::MayOffer, Said::GoesOn];
    assert_eq!(said(&codex), want);
}
