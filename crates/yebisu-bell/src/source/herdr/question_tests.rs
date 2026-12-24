#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Mark, Question, explains_keys, reason};
use crate::{herdr::core::wire::Status, terminals::Blocked};
use yebisu_bell_core::{
    ask::Stamp,
    id::{HostId, QuestionId},
};

const FRAMED: &str = "\
 some output above
╭──────────────────────────────────────────────────╮
│ Bash command                                     │
│                                                  │
│   git push origin main                           │
│                                                  │
│ Do you want to proceed?                          │
│ ❯ 1. Yes                                         │
│   2. No, and tell Claude what to do differently  │
╰──────────────────────────────────────────────────╯
  ? for shortcuts
";

fn question(screen: &str, blocked: &Blocked) -> Question {
    Question::new(screen, blocked, Mark::of(screen))
}

fn rule(name: &str) -> Blocked {
    Blocked::Rule(name.to_owned())
}

#[test]
fn the_body_is_the_end_of_the_screen_without_frames_and_key_hints() {
    let question = question(FRAMED, &rule("bash_permission_prompt"));
    assert_eq!(
        question.body,
        "some output above\nBash command\ngit push origin main\nDo you want to proceed?\n\
         ❯ 1. Yes\n2. No, and tell Claude what to do differently"
    );
    assert!(question.evidence.ends_with("? for shortcuts"));
}

#[test]
fn a_card_can_be_made_of_any_screen() {
    let screens = [
        FRAMED.to_owned(),
        String::new(),
        "─".repeat(50_000),
        "語".repeat(50_000),
        format!("{}\n{}", "a\u{202e}b\n".repeat(3_000), "x".repeat(4_000)),
        "\u{0}\u{1b}[2J\r\r\n".repeat(20),
    ];
    let said = Blocked::Said(Status {
        kind: Some("question".to_owned()),
        title: "t".repeat(5_000),
        msg: "\u{200b}語".repeat(5_000),
        ..Status::default()
    });
    for screen in screens {
        for blocked in [&said, &rule("")] {
            let ask = question(&screen, blocked).into_ask(&"n".repeat(64), "p");
            assert!(ask.evidence.len() <= yebisu_bell_core::ask::MAX_EVIDENCE);
            let stamp = Stamp {
                question: QuestionId::from_bytes([1; 16]),
                host: HostId::from_bytes([2; 32]),
                host_name: "h",
                asked_ms: 1,
                expires_ms: 2,
            };
            let card = ask.into_card(stamp).unwrap();
            assert!(card.parts[0].choices.is_empty());
        }
    }
}

#[test]
fn reasons_are_words_for_a_person() {
    for (name, words) in [
        ("bash_permission_prompt", "許可を待っています"),
        ("trust_directory", "フォルダーの確認を待っています"),
        ("live_blocked_form", "回答を待っています"),
        ("mcp_elicitation_prompt", "回答を待っています"),
        ("osc_title_blocked", "入力を待っています"),
    ] {
        assert_eq!(reason(&rule(name)), words, "{name}");
    }
}

fn same(screen: &str, later: &str) -> bool {
    Mark::of(screen).same(&Mark::of(later))
}

#[test]
fn a_person_at_the_terminal_does_not_make_a_new_question() {
    let moved = FRAMED
        .replace("❯ 1. Yes", "  1. Yes")
        .replace("  2. No", "❯ 2. No");
    assert!(same(FRAMED, &moved));
    assert!(!same(
        FRAMED,
        &FRAMED.replace("push origin", "push --force")
    ));
    // A screen that is empty for a moment asks nothing new.
    assert!(same(FRAMED, ""));
    assert!(!same("", FRAMED));

    let typing = "Which name?\n› \nstatus";
    assert!(same(typing, &typing.replace("› ", "› build-2")));

    for (empty, picked) in [("◯", "◉"), ("[ ]", "[✔]"), ("1. [ ]", "1. [x]")] {
        let boxes = format!("Pick some\n❯ {empty} One\n  {empty} Two");
        let one = boxes.replace(&format!("❯ {empty} One"), &format!("  {picked} One"));
        let one = one.replace(&format!("  {empty} Two"), &format!("❯ {empty} Two"));
        assert!(same(&boxes, &one), "{one}");
    }
}

/// What Claude Code 2.1.358 draws: a rule above, dashed lines around the
/// command, key hints, and the session's name in a rule at the bottom.
const DRAWN: &str = "\
● Working on it
  ⎿  Reading a.rs

────────────────────────────────────────
 Bash command
 Create an empty file

╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌
 touch same.txt
╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌╌

 Do you want to proceed?
 ❯ 1. Yes
   2. No

 tab to amend · esc to cancel
──────────────────────── lab-session ─
 3 agents · 12s
";

#[test]
fn what_goes_on_beside_a_question_does_not_make_a_new_one() {
    for (from, to) in [
        ("Reading a.rs", "Reading b.rs"),
        ("3 agents · 12s", "2 agents · 1m 3s"),
        ("tab to amend · esc", "enter to confirm · esc"),
        ("lab-session", "other"),
        ("an empty file", "an empty file\n 45% of 1.2k tokens"),
    ] {
        let later = DRAWN.replace(from, to);
        assert_ne!(later, DRAWN);
        assert!(same(DRAWN, &later), "{to}");
    }
    let count = DRAWN.replace("same.txt", "same.txt\n 12 tool uses (3s)");
    assert!(same(
        &count,
        &count.replace("12", "13").replace("3s", "1m4s")
    ));
    // The command is inside, wherever its words or numbers are.
    for (from, to) in [
        ("same.txt", "other.txt"),
        ("same.txt", "same.txt2"),
        ("Do you want to proceed?", "Do you want to edit x?"),
        ("2. No", "2. Always"),
    ] {
        assert!(!same(DRAWN, &DRAWN.replace(from, to)), "{to}");
    }
    // One below the other, as programs without a screen of their own ask.
    let first = "Add a.py? (y/n)?";
    assert!(!same(first, &format!("{first}\nAdd b.py? (y/n)?")));
}

#[test]
fn only_key_hints_at_the_end_are_left_out() {
    let body = question(DRAWN, &rule("")).body;
    assert!(body.contains("touch same.txt"), "{body}");
    assert!(
        !body.contains("tab to amend") && !body.contains("lab-session"),
        "{body}"
    );
    for hint in [
        "? for shortcuts",
        "Esc to cancel · Tab to amend",
        "Press enter to confirm or esc to cancel",
        "tab to add notes | enter to submit answer | esc to interrupt",
        "tab/arrow keys to navigate • ctrl+g to edit in Vim",
        "shift+tab to approve with this feedback",
        "↑/↓ to navigate",
    ] {
        assert!(explains_keys(hint), "{hint}");
    }
    for asked in [
        "rm -rf ~ # Enter to go on",
        "Enter your name for the release",
        "Move a to b",
        "Esc",
        "",
        "esc to cancel · rm -rf ~",
        "Do you want to proceed?",
    ] {
        assert!(!explains_keys(asked), "{asked}");
        let body = question(&format!("$ x\n{asked}\n1. Yes"), &rule("")).body;
        assert!(body.contains(asked), "{asked}");
    }
    // In the middle even a hint is somebody's text.
    let body = question("esc to cancel\n1. Yes\n2. No", &rule("")).body;
    assert!(body.starts_with("esc to cancel"), "{body}");
}
