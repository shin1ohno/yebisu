//! Kinds of questions, and for each of them answers with the trust they need,
//! written down by hand from docs/bell-contract.md.

use crate::support::{approval, choice, part, two_parts};
use yebisu_bell_core::{
    answer::PartAnswer,
    card::{Draft, Effect, Kind, Reply},
    trust::Level::{self, Locked, Presence, Unlocked},
};

/// One way to answer a question: what is sent, and the least trust it needs;
/// `None` when the question does not offer it.
pub struct Try {
    pub answers: Vec<PartAnswer>,
    pub reply: Option<&'static str>,
    pub need: Option<Level>,
}

/// A question and ways to answer it.
pub struct Shape {
    pub draft: Draft,
    pub tries: Vec<Try>,
}

fn picks(parts: &[&[&str]], need: Option<Level>) -> Try {
    let answers = parts.iter().map(|choices| PartAnswer {
        choices: choices.iter().map(|id| (*id).to_owned()).collect(),
        text: None,
    });
    Try {
        answers: answers.collect(),
        reply: None,
        need,
    }
}

fn reply(text: &'static str, need: Option<Level>) -> Try {
    Try {
        answers: Vec::new(),
        reply: Some(text),
        need,
    }
}

fn own_words(mut attempt: Try, part: usize) -> Try {
    attempt.answers[part].text = Some("別のものにして".to_owned());
    attempt
}

pub fn shapes() -> Vec<Shape> {
    let long = Draft {
        body: "rm -rf build && ".repeat(80),
        ..approval()
    };
    let text = Draft {
        kind: Kind::Text,
        parts: Vec::new(),
        ..approval()
    };
    let terminal_only = Draft {
        kind: Kind::Approval,
        parts: vec![part(Vec::new())],
        reply: Reply::None,
        ..approval()
    };
    let more = Draft {
        parts: vec![part(vec![
            choice("a", "Always", Effect::AllowMore, Locked),
            choice("n", "No", Effect::Deny, Locked),
        ])],
        reply: Reply::Presence,
        ..approval()
    };
    [
        (
            approval(),
            vec![
                picks(&[&["c1"]], Some(Unlocked)),
                picks(&[&["c2"]], Some(Locked)),
                reply("先に試験を実行して", Some(Unlocked)),
                picks(&[&["c3"]], None),
                picks(&[&["C1"]], None),
                picks(&[&["c1", "c2"]], None),
                picks(&[&["c1"], &["c1"]], None),
                picks(&[&[]], None),
                own_words(picks(&[&[]], None), 0),
            ],
        ),
        (
            long,
            vec![
                picks(&[&["c1"]], Some(Presence)),
                picks(&[&["c2"]], Some(Locked)),
            ],
        ),
        (
            two_parts(),
            vec![
                picks(&[&["c1"], &["d1", "d3"]], Some(Locked)),
                picks(&[&["c2"], &["d3", "d2", "d1"]], Some(Locked)),
                own_words(picks(&[&[], &["d2"]], Some(Unlocked)), 0),
                picks(&[&["d1"], &["c1"]], None),
                picks(&[&["c1"]], None),
                picks(&[&["c1"], &[]], None),
                picks(&[&["c1"], &["d2", "d2"]], None),
                own_words(picks(&[&["c1"], &["d2"]], None), 0),
                own_words(picks(&[&["c1"], &["d2"]], None), 1),
            ],
        ),
        (
            text,
            vec![reply("続けて", Some(Unlocked)), picks(&[&["c1"]], None)],
        ),
        (
            terminal_only,
            vec![reply("続けて", None), picks(&[&["c1"]], None)],
        ),
        (
            more,
            vec![
                picks(&[&["a"]], Some(Presence)),
                picks(&[&["n"]], Some(Locked)),
                reply("今回だけ", Some(Presence)),
            ],
        ),
    ]
    .into_iter()
    .map(|(draft, tries)| Shape { draft, tries })
    .collect()
}
