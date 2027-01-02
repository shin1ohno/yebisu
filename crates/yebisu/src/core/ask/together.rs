//! Questions that several agents ask in the same words, so that one answer
//! can be for all of them (`Design::same_once`).
//!
//! The list of what never shares an answer is longer than of what does. Only
//! a permission prompt of which every part is known can: its rows are
//! compared one by one, and the folder, the one row that may differ, is told
//! apart for each agent. A question that is marked for its risk, that its
//! program warns of, that a terminal may not show whole, whose change is not
//! on the screen, whose path was cut, or that takes words is asked by each
//! agent for itself.
use super::{
    dialog::Layout,
    facts::{Facts, Note},
    parse::{Ask, Choice},
    rows::Written,
    short::Short,
};

/// The part of a question that all who ask it have in common, and where this
/// one would do it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Together {
    /// Every row of it but the one that names the folder.
    rows: Written,
    /// Yes, this once; and no. The lasting answers are for one agent alone.
    answers: [Choice; 2],
    /// What each key of the prompt answers, in a word.
    keys: Vec<(String, &'static str)>,
    /// The folder, when the question names it.
    pub(crate) folder: Option<String>,
}

impl Together {
    /// Whether two agents ask the very same thing: every row is the same, also
    /// in terminals of two widths. `Written::same` lets a space go that a
    /// wider terminal may have broken at; there one agent is read again, and
    /// here `git add .env` and `git add . env` would be one question.
    pub(crate) fn same(&self, other: &Self) -> bool {
        self.asks_for(other) && self.rows.rows == other.rows.rows
    }

    /// Whether one agent still asks what it asked when this was noted, whose
    /// terminal may have another width by now.
    pub(crate) fn still(&self, now: &Self) -> bool {
        self.asks_for(now) && self.rows.same(&now.rows)
    }

    fn asks_for(&self, other: &Self) -> bool {
        self.answers == other.answers && self.keys == other.keys
    }

    /// Yes, this once; and no.
    pub(crate) fn answers(&self) -> &[Choice; 2] {
        &self.answers
    }
}

/// Whether nothing is said of it but the agent's own reason: a program that
/// warns, that counts what comes next or that may have left out the folder
/// wants it read for itself.
fn is_plain(facts: &Facts) -> bool {
    let told = |note: &Note| matches!(note, Note::Told(_));
    !facts.broken && !facts.notes.iter().any(told)
}

/// Whether a change to a file is on the screen: Codex shows it only after it
/// was allowed.
fn shows_change(facts: &Facts) -> bool {
    let change = |note: &Note| matches!(note, Note::Change(_));
    let changes = matches!(facts.verb, "Create" | "Edit" | "Overwrite" | "Write");
    !changes || facts.notes.iter().any(change)
}

/// Whether a program cut a path that says where something happens, as Claude
/// Code does in the middle of a long one: what it left out may be what tells
/// one folder from another. Where the host says that the program runs is no
/// help, for a command can run elsewhere.
fn cuts_path(facts: &Facts) -> bool {
    let is_cut = |path: &String| path.contains('…') || path.contains("...");
    // In a command it is a word like any other.
    let named = facts.verb != "Run" && facts.subject.iter().any(is_cut);
    named || facts.place.iter().any(is_cut)
}

/// An answer for this one question.
fn once(choice: &Choice, word: &str) -> bool {
    let plain = |short: Short| short.word == word && short.scope.is_empty();
    !choice.lasts() && choice.short().is_some_and(plain)
}

impl Ask {
    /// What another agent has to ask as well to share its answer with this
    /// one; `None` when this question is always asked for itself.
    pub(super) fn find_together(&self) -> Option<Together> {
        // In a low terminal Claude Code leaves out rows without a word.
        let low = self.closed && self.layout == Some(Layout::Ruled);
        if self.risk.is_some() || self.is_partial() || low {
            return None;
        }
        let facts = self.facts().filter(is_plain).filter(shows_change)?;
        if cuts_path(&facts) {
            return None;
        }
        let (first, last) = (self.choices.first()?, self.choices.last()?);
        if !once(first, "Allow") || !once(last, "Deny") {
            return None;
        }
        // The others are never given for several, and may name a folder in
        // their own words; but they have to be known, and at the same keys.
        let keys = self.choices.iter().map(|choice| {
            let short = choice.short()?;
            Some((choice.key.clone(), short.word))
        });
        let keys: Vec<_> = keys.collect::<Option<_>>()?;
        Some(Together {
            rows: self.without_folder(&facts)?,
            answers: [first.clone(), last.clone()],
            keys,
            folder: facts.place,
        })
    }

    /// Its rows without the one that says where it runs. `None` when that is
    /// not where it is known to stand.
    fn without_folder(&self, facts: &Facts) -> Option<Written> {
        let range = self.range();
        let Some(folder) = &facts.place else {
            return Some(self.written(range.start));
        };
        // Right under what is asked about.
        let at = *self.parts.get(1)?;
        let named = self.lines.get(at)?.strip_prefix("Runs in ")? == folder;
        if self.layout != Some(Layout::Ruled) || !named {
            return None;
        }
        let mut ask = self.clone();
        // An empty text in its place keeps every other row where it is.
        ask.lines[at].clear();
        Some(ask.written(range.start))
    }

    /// The question of several agents as one card shows it: without the line
    /// that says where this one of them would do it.
    pub(crate) fn for_several(&self) -> Self {
        let mut ask = self.clone();
        let named = self.together.as_ref().is_some_and(|t| t.folder.is_some());
        let at = self.parts.get(1).filter(|at| **at < self.lines.len());
        let Some(at) = at.copied().filter(|_| named) else {
            return ask;
        };
        ask.lines.remove(at);
        if at < ask.indents.len() {
            ask.indents.remove(at);
        }
        let below = |line: &mut usize| *line -= usize::from(*line > at);
        ask.gaps.iter_mut().for_each(below);
        ask.gaps.dedup();
        ask.input.iter_mut().for_each(below);
        ask
    }
}

#[cfg(test)]
#[path = "together_tests.rs"]
mod tests;
