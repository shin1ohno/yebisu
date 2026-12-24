#![allow(clippy::unwrap_used, clippy::expect_used)]

use super::{Mark, Question, reason};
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

#[test]
fn a_person_at_the_terminal_does_not_make_a_new_question() {
    let mark = Mark::of(FRAMED);
    let moved = FRAMED
        .replace("❯ 1. Yes", "  1. Yes")
        .replace("  2. No", "❯ 2. No");
    assert!(mark.same(&Mark::of(&moved)));
    assert!(!mark.same(&Mark::of(&FRAMED.replace("push origin", "push --force"))));
    assert!(!mark.same(&Mark::of("")));

    let typing = "Which name?\n› \nstatus";
    let typed = Mark::of(&typing.replace("› ", "› build-2"));
    assert!(Mark::of(typing).same(&typed));

    let boxes = "Pick some\n❯ ◯ One\n  ◯ Two";
    let picked = Mark::of(&boxes.replace("❯ ◯", "❯ ◉"));
    assert!(Mark::of(boxes).same(&picked));
}
