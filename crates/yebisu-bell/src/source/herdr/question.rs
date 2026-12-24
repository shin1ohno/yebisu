//! What a waiting agent asks, as far as its screen tells.

use super::waits::Look;
use crate::terminals::{Blocked, Terminals};
use std::collections::BTreeSet;
use yebisu_bell_core::{
    ask::Ask,
    card::{Kind, Part, Reply},
    text,
};

/// Lines of the screen shown on a card.
const BODY_LINES: usize = 14;
/// Bytes of them; a card holds 900.
const BODY_BYTES: usize = 860;
/// Bytes of the whole screen kept as evidence.
const MAX_SCREEN: usize = 64 * 1024;

/// What a look at the screen found.
#[derive(Clone, Debug)]
pub(super) enum Seen {
    /// The question that was already shown.
    Same,
    /// The agent does not wait any more; its server will say so soon.
    NotWaiting,
    Question(Question),
    /// The screen could not be read.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Question {
    title: String,
    body: String,
    evidence: String,
    pub(super) mark: Mark,
}

/// Reads the screen, and asks the server why it takes the agent for blocked
/// when the screen shows something new.
pub(super) async fn look(terminals: Terminals, look: Look) -> Seen {
    let Ok(screen) = terminals.text(&look.key).await else {
        return Seen::Nothing;
    };
    let mark = Mark::of(&screen);
    if look.known.as_ref().is_some_and(|known| known.same(&mark)) {
        return Seen::Same;
    }
    // Asked after the screen was read: blocked now means that the text above
    // was the question, or that the next look will find a new one.
    match terminals.blocked(&look.key).await {
        Ok(Some(blocked)) => Seen::Question(Question::new(&screen, &blocked, mark)),
        Ok(None) => Seen::NotWaiting,
        // The text is worth showing without the reason, once.
        Err(_) if look.known.is_none() => {
            let unknown = Blocked::Rule(String::new());
            Seen::Question(Question::new(&screen, &unknown, mark))
        }
        Err(_) => Seen::Nothing,
    }
}

impl Question {
    fn new(screen: &str, blocked: &Blocked, mark: Mark) -> Self {
        let lines = lines(screen);
        let evidence: Vec<&str> = lines.iter().map(String::as_str).collect();
        let mut body = String::new();
        if let Blocked::Said(status) = blocked {
            for said in [&status.title, &status.msg] {
                let said = text::cut(&text::clean(said.trim()), BODY_BYTES / 3).0;
                if !said.is_empty() {
                    body.push_str(&said);
                    body.push('\n');
                }
            }
        }
        let shown = body_lines(&lines, BODY_BYTES - body.len());
        body.push_str(&shown.join("\n"));
        Self {
            title: reason(blocked).to_owned(),
            body,
            evidence: text::cut(&evidence.join("\n"), MAX_SCREEN).0,
            mark,
        }
    }

    /// For an agent whose screen could not be read.
    pub(super) fn unread() -> Self {
        Self {
            title: OTHER.to_owned(),
            body: String::new(),
            evidence: String::new(),
            mark: Mark::default(),
        }
    }

    pub(super) fn into_ask(self, agent: &str, place: &str) -> Ask {
        Ask {
            agent: agent.to_owned(),
            place: place.to_owned(),
            kind: Kind::Text,
            title: format!("{agent} が{}", self.title),
            body: self.body,
            parts: vec![Part {
                header: String::new(),
                text: "ターミナルで回答してください。".to_owned(),
                multi: false,
                custom: false,
                choices: Vec::new(),
            }],
            reply: Reply::None,
            evidence: self.evidence,
        }
    }
}

const OTHER: &str = "入力を待っています";

/// Why the agent waits, for a person. Herdr's rules have names such as
/// `bash_permission_prompt`; unknown ones get the general words.
fn reason(blocked: &Blocked) -> &'static str {
    let word = match blocked {
        Blocked::Rule(rule) => rule.as_str(),
        Blocked::Said(status) => status.kind.as_deref().unwrap_or_default(),
    };
    let words = [
        ("permission", "許可を待っています"),
        ("workflow", "許可を待っています"),
        ("auth", "サインインを待っています"),
        ("trust", "フォルダーの確認を待っています"),
        ("update", "更新の確認を待っています"),
        ("question", "回答を待っています"),
        ("elicitation", "回答を待っています"),
        ("form", "回答を待っています"),
    ];
    words
        .iter()
        .find(|(part, _)| word.contains(part))
        .map_or(OTHER, |(_, reason)| reason)
}

/// Characters that only draw frames.
fn draws(character: char) -> bool {
    matches!(character, '\u{2500}'..='\u{259f}' | '\u{23bd}' | '\u{23bc}')
}

/// The lines with words, cleaned and without the frames around them.
fn lines(screen: &str) -> Vec<String> {
    let mut start = screen.len().saturating_sub(MAX_SCREEN);
    while !screen.is_char_boundary(start) {
        start += 1;
    }
    text::clean(&screen[start..])
        .lines()
        .map(|line| {
            let framed = |character: char| draws(character) || character == ' ';
            line.trim_matches(framed).to_owned()
        })
        .filter(|line| {
            let word = |character: char| character != '-' && character != '=' && character != '_';
            line.chars().any(word)
        })
        .collect()
}

/// The last lines, without the ones that only explain keys.
fn body_lines(lines: &[String], room: usize) -> Vec<&str> {
    let mut left = room;
    let mut shown: Vec<&str> = lines
        .iter()
        .rev()
        .filter(|line| !explains_keys(line))
        .take(BODY_LINES)
        .map_while(|line| {
            left = left.checked_sub(line.len() + 1)?;
            Some(line.as_str())
        })
        .collect();
    shown.reverse();
    if shown.is_empty() {
        // One line longer than a card: the origin cuts it in the middle.
        shown.extend(lines.last().map(String::as_str));
    }
    shown
}

fn explains_keys(line: &str) -> bool {
    let line = line.to_lowercase();
    ["esc to ", "enter to ", "for shortcuts"]
        .iter()
        .any(|part| line.contains(part))
}

/// Recognises the same question on a later screen, although a person may have
/// moved the selection or begun to type at the terminal.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Mark {
    /// Lines that belong to the question.
    fixed: BTreeSet<String>,
    /// Lines with a selection mark or a cursor in front.
    chosen: BTreeSet<String>,
}

impl Mark {
    pub(super) fn of(screen: &str) -> Self {
        let mut mark = Self::default();
        let lines = lines(screen);
        for line in body_lines(&lines, usize::MAX) {
            let rest = line.trim_start_matches(pointer).trim_start();
            let rest = rest.trim_start_matches(ticked).trim_start();
            if line.starts_with(pointer) {
                mark.chosen.insert(rest.to_owned());
            } else {
                mark.fixed.insert(rest.to_owned());
            }
        }
        mark
    }

    /// Whether every fixed line of one is still on the other: a line that is
    /// selected in one of them, or typed into, does not count.
    pub(super) fn same(&self, other: &Self) -> bool {
        let kept = |from: &Self, to: &Self| {
            from.fixed
                .iter()
                .all(|line| to.fixed.contains(line) || to.chosen.contains(line))
        };
        kept(self, other) && kept(other, self)
    }
}

/// In front of the selected option, or of the line a person types into.
fn pointer(character: char) -> bool {
    matches!(character, '❯' | '›' | '>' | '▶' | '►' | '▸' | '➜' | '→')
}

/// A box that shows whether an option is picked.
fn ticked(character: char) -> bool {
    matches!(
        character,
        '●' | '○' | '◉' | '◯' | '☐' | '☑' | '☒' | '◻' | '◼' | '✔'
    )
}

#[cfg(test)]
#[path = "question_tests.rs"]
mod tests;
