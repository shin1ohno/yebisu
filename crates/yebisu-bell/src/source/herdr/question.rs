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
    /// The server does not confirm that the agent waits. It will say soon that
    /// it does not, or the text is all there is to show.
    Doubtful(Question),
    Question(Question),
    /// The screen could not be read.
    Nothing,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Question {
    title: String,
    body: String,
    evidence: String,
    /// Nothing for a question whose screen could not be read.
    pub(super) mark: Option<Mark>,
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
    let question = |blocked: &Blocked| Question::new(&screen, blocked, mark);
    // Asked after the screen was read: blocked now means that the text above
    // was the question, or that the next look will find a new one.
    match terminals.blocked(&look.key).await {
        // Behind what covers it waits the question that was asked.
        Ok(Some(Blocked::Covered)) if look.known.is_some() => Seen::Same,
        Ok(Some(blocked)) => Seen::Question(question(&blocked)),
        Ok(None) => Seen::Doubtful(question(&Blocked::Covered)),
        // The text is worth showing without the reason, once.
        Err(_) if look.known.is_none() => Seen::Question(question(&Blocked::Covered)),
        Err(_) => Seen::Nothing,
    }
}

impl Question {
    pub(super) fn new(screen: &str, blocked: &Blocked, mark: Mark) -> Self {
        let lines = Lines::of(screen);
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
        body.push_str(&lines.body(BODY_BYTES - body.len()).join("\n"));
        Self {
            title: reason(blocked).to_owned(),
            body,
            evidence: text::cut(&lines.all.join("\n"), MAX_SCREEN).0,
            mark: Some(mark),
        }
    }

    /// For an agent whose screen could not be read.
    pub(super) fn unread() -> Self {
        Self {
            title: OTHER.to_owned(),
            body: String::new(),
            evidence: String::new(),
            mark: None,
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
        Blocked::Covered => "",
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

/// Characters of the lines between an agent's output and its question. Dashed
/// ones are not among them: they part a question from its command or diff.
fn rules(character: char) -> bool {
    matches!(
        character,
        '─' | '━' | '═' | '▔' | '▁' | '╭' | '╮' | '┌' | '┐'
    )
}

/// The shortest line of them that counts, in characters.
const RULE: usize = 12;

/// A screen's lines with words, cleaned and without the frames around them.
struct Lines {
    all: Vec<String>,
    /// The first one below a rule.
    ruled: Option<usize>,
}

impl Lines {
    fn of(screen: &str) -> Self {
        let mut start = screen.len().saturating_sub(MAX_SCREEN);
        while !screen.is_char_boundary(start) {
            start += 1;
        }
        let mut lines = Self {
            all: Vec::new(),
            ruled: None,
        };
        for line in text::clean(&screen[start..]).lines() {
            let line = line.trim();
            // One may have a name in it, which is not part of the question.
            if line.chars().take_while(|part| rules(*part)).count() >= RULE {
                lines.ruled.get_or_insert(lines.all.len());
                continue;
            }
            let framed = |character: char| draws(character) || character == ' ';
            let line = line.trim_matches(framed);
            let word = |character: char| !matches!(character, '-' | '=' | '_');
            if line.chars().any(word) {
                lines.all.push(line.to_owned());
            }
        }
        lines
    }

    /// Without the last lines if they only explain keys: one, and what may be
    /// below it. Anywhere else such words belong to what is asked.
    fn without_hints(&self) -> impl DoubleEndedIterator<Item = &str> {
        let last = self.all.len().saturating_sub(HINTS);
        let kept = move |(at, line): &(usize, &String)| *at < last || !explains_keys(line);
        self.all
            .iter()
            .enumerate()
            .filter(kept)
            .map(|(_, line)| line.as_str())
    }

    /// The end of the screen, for the card.
    fn body(&self, room: usize) -> Vec<&str> {
        let mut left = room;
        let mut shown: Vec<&str> = self
            .without_hints()
            .rev()
            .take(BODY_LINES)
            .map_while(|line| {
                left = left.checked_sub(line.len() + 1)?;
                Some(line)
            })
            .collect();
        shown.reverse();
        if shown.is_empty() {
            // One line longer than a card: the origin cuts it in the middle.
            shown.extend(self.all.last().map(String::as_str));
        }
        shown
    }
}

/// Last lines that may be hints.
const HINTS: usize = 2;

/// Whether a line consists of key hints alone, such as
/// `↑/↓ to navigate · enter to select · esc to cancel`.
fn explains_keys(line: &str) -> bool {
    let names = [
        "?", "alt", "arrow", "ctrl", "enter", "esc", "shift", "space", "tab", "←", "↑", "→", "↓",
    ];
    let combines = |keys: &str| {
        let mut parts = keys.split(['+', '-', '/']);
        parts.clone().any(|part| names.contains(&part))
            && parts.all(|part| names.contains(&part) || part.chars().count() == 1)
    };
    line.to_lowercase().split(['·', '•', '|']).all(|hint| {
        let hint = hint.trim();
        let hint = hint.strip_prefix("press ").unwrap_or(hint);
        let keys = [" to ", " for "]
            .iter()
            .find_map(|word| Some(hint.split_once(word)?.0));
        keys.is_some_and(|keys| combines(keys.trim_end_matches(" keys")))
    })
}

/// Recognises a question on a later screen, although a person may have moved
/// the selection or begun to type at the terminal, and although something
/// beside the question goes on: a clock, or the progress of another agent.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Mark {
    /// Lines of the question, except the selected one.
    asked: BTreeSet<String>,
    /// Every line on the screen.
    shown: BTreeSet<String>,
}

impl Mark {
    pub(super) fn of(screen: &str) -> Self {
        let lines = Lines::of(screen);
        let question: Vec<&str> = lines.without_hints().collect();
        // What is below the last option is not the question's.
        let end = question
            .iter()
            .rposition(|line| offers(line) || asks(line))
            .map_or(question.len(), |last| last + 1);
        // Without a rule above it, as much as the card shows.
        let start = lines
            .ruled
            .filter(|start| *start < end)
            .unwrap_or_else(|| end.saturating_sub(BODY_LINES));
        Self {
            asked: question
                .iter()
                .take(end)
                .skip(start)
                .filter(|line| !line.starts_with(pointer))
                .map(|line| steady(line))
                .collect(),
            shown: lines.all.iter().map(|line| steady(line)).collect(),
        }
    }

    /// Whether `later` still shows this question. Another one takes the place
    /// of a line, or adds one that asks. A line that only came or only went is
    /// not enough.
    pub(super) fn same(&self, later: &Self) -> bool {
        let lost = self.asked.iter().any(|line| !later.shown.contains(line));
        let mut new = later
            .asked
            .iter()
            .filter(|line| !self.shown.contains(*line));
        !new.any(|line| lost || asks(line))
    }
}

/// Whether a line is an option: `1. Yes`, `2) No`, `◯ Lint`, `❯ Submit`.
fn offers(line: &str) -> bool {
    let choice = line.trim_start_matches(pointer).trim_start();
    let after = choice.trim_start_matches(|character: char| character.is_ascii_digit());
    line.starts_with(pointer)
        || (matches!(choice.len() - after.len(), 1 | 2) && after.starts_with(['.', ')']))
        || choice.starts_with(ticked)
        || BOXES.iter().any(|tick| choice.starts_with(tick))
}

/// Whether a line asks something. A `?` alone is the name of a key.
fn asks(line: &str) -> bool {
    let question = |word: &str| word.len() > 1 && word.ends_with('?');
    line.contains('？') || line.split_whitespace().any(question)
}

/// A line without what may change while it stays the same: the selection,
/// ticks, and numbers that count something.
fn steady(line: &str) -> String {
    let line = line.trim_start_matches(pointer).trim_start();
    let line = BOXES
        .iter()
        .fold(line.to_owned(), |line, tick| line.replacen(tick, "", 1));
    let words = line.split_whitespace().map(|word| {
        if counts(word) {
            "#"
        } else {
            word.trim_start_matches(ticked)
        }
    });
    words
        .filter(|word| !word.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}

/// Whether a word is a number, a time or a share: `12`, `(1m3s`, `1.2k`,
/// `45%`, `10:41:22`. A name with a number in it, such as `file2`, is not.
fn counts(word: &str) -> bool {
    let word = word.trim_matches(['(', ')', ',', ';', '…']);
    let part = |character: char| {
        character.is_ascii_digit()
            || matches!(
                character,
                '%' | ',' | '.' | '/' | ':' | 'M' | 'h' | 'k' | 'm' | 's'
            )
    };
    word.starts_with(|character: char| character.is_ascii_digit()) && word.chars().all(part)
}

/// Boxes made of letters, empty and picked.
const BOXES: [&str; 5] = ["[ ]", "[x]", "[X]", "[✓]", "[✔]"];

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
