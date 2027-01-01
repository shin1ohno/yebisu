//! Evidence or nothing: a statement leaves the host only when the moment it
//! points to replays and shows its words. What no screen can show, an exit code
//! or a program's report about itself, is said to come from the recording's
//! events, and never borrows words that happen to stand there.

use super::{
    By, Evidence, Fact, FullReport, Report, Row, Source, Statement, words, words::squeeze,
};
use crate::model::{Event, Place};
use std::rc::Rc;

/// Screens kept, for statements of one task often share a moment.
const KEPT: usize = 6;

/// Characters of a longer sentence that still tell which one it is.
const LEAST: usize = 12;

/// A statement and the moments that may show it, the best first.
#[derive(Debug, Clone)]
pub(super) struct Draft {
    pub fact: Fact,
    tries: Vec<Try>,
}

#[derive(Debug, Clone)]
struct Try {
    place: Place,
    quote: String,
    by: By,
    /// Words that tell this moment from one that merely looks alike: two
    /// dialogs ask the same question about different commands.
    with: Option<String>,
}

impl Draft {
    /// A fact that nothing proves yet.
    pub fn new(fact: Fact) -> Self {
        Self {
            fact,
            tries: Vec::new(),
        }
    }

    /// The screen at `place` says it, in the words of `quote`.
    pub fn shown(self, place: Place, quote: impl Into<String>) -> Self {
        self.also(place, quote, None)
    }

    /// The same, if `with` stands there as well.
    pub fn shown_with(self, place: Place, quote: impl Into<String>, with: &str) -> Self {
        self.also(place, quote, Some(with.to_owned()))
    }

    fn also(mut self, place: Place, quote: impl Into<String>, with: Option<String>) -> Self {
        self.tries.push(Try {
            place,
            quote: quote.into(),
            by: By::Screen,
            with,
        });
        self
    }

    /// An event at `place` says it; `context` is what the reader finds on the
    /// screen there.
    pub fn by(mut self, by: By, place: Place, context: Option<String>) -> Self {
        self.tries.push(Try {
            place,
            quote: context.unwrap_or_default(),
            by,
            with: None,
        });
        self
    }
}

/// The source's screens, the newest few remembered.
pub(super) struct Screens<'a, S> {
    pub source: &'a mut S,
    kept: Vec<(Place, Option<Rc<Vec<String>>>)>,
}

impl<'a, S: Source> Screens<'a, S> {
    pub fn new(source: &'a mut S) -> Self {
        Self {
            source,
            kept: Vec::with_capacity(KEPT),
        }
    }

    pub fn at(&mut self, place: Place) -> Option<Rc<Vec<String>>> {
        if let Some((_, screen)) = self.kept.iter().find(|(known, _)| *known == place) {
            return screen.clone();
        }
        let screen = self.source.screen(place).map(Rc::new);
        if self.kept.len() == KEPT {
            self.kept.remove(0);
        }
        self.kept.push((place, screen.clone()));
        screen
    }

    /// The statement with the first evidence that replays.
    pub fn prove(&mut self, draft: Draft) -> Option<Statement> {
        let Draft { fact, tries } = draft;
        for Try {
            place,
            mut quote,
            by,
            with,
        } in tries
        {
            let Some(screen) = self.at(place) else {
                continue;
            };
            if by == By::Screen {
                let holds = supports(&fact, &quote)
                    && shows(&screen, &quote)
                    && with.is_none_or(|with| shows(&screen, &with));
                if !holds {
                    continue;
                }
            } else if !shows(&screen, &quote) {
                quote.clear();
            }
            return Some(Statement {
                fact,
                evidence: Evidence { place, quote, by },
            });
        }
        None
    }

    /// Whether a statement still holds against the recording.
    fn holds(&mut self, statement: &Statement) -> bool {
        let Evidence { place, quote, by } = &statement.evidence;
        let Some(screen) = self.at(*place) else {
            return false;
        };
        let shown = shows(&screen, quote);
        if *by == By::Screen {
            shown && supports(&statement.fact, quote)
        } else {
            (shown || quote.is_empty()) && !self.contradicted(&statement.fact, *place)
        }
    }

    /// Whether the event at the place says something else than the fact.
    fn contradicted(&mut self, fact: &Fact, place: Place) -> bool {
        let mut wrong = false;
        let read = self
            .source
            .entries(place.uid, place.at, place.at, &mut |entry| {
                if entry.seq == place.seq {
                    wrong = !agrees(fact, &entry.event);
                }
            });
        wrong || read.is_err()
    }
}

/// Whether an event can be what a fact is about. Events of other kinds say
/// nothing about it.
fn agrees(fact: &Fact, event: &Event) -> bool {
    match (fact, event) {
        (Fact::Exited { code } | Fact::Closed { code }, Event::Ended { code: recorded, .. }) => {
            *recorded == Some(*code)
        }
        (
            Fact::Ended { signal, reason },
            Event::Ended {
                signal: recorded,
                reason: word,
                ..
            },
        ) => signal == recorded && *reason == words::quote(word),
        (Fact::Blocked { said, .. }, Event::Status(status)) => status
            .as_deref()
            .is_some_and(|status| status.state == "blocked" && *said == words::quote(&status.msg)),
        (Fact::Error { said } | Fact::Limit { said }, Event::Status(status)) => status
            .as_deref()
            .is_some_and(|status| *said == words::quote(&status.msg)),
        _ => true,
    }
}

/// Whether a quote says what the fact claims: a fact with words of its own is
/// proved by these words, not by whatever stood on the screen.
pub(super) fn supports(fact: &Fact, quote: &str) -> bool {
    let quote = squeeze(quote);
    if quote.is_empty() {
        return false;
    }
    let words = match fact {
        Fact::Said { text } | Fact::SaidNotDone { text } => words::without_more(text).0,
        Fact::Asks { question, .. } => question,
        Fact::Error { said } | Fact::Limit { said } => said,
        Fact::Commit { id, .. } if !id.is_empty() => id,
        // The command that made it says what it is about, or that it commits.
        Fact::Commit { subject, .. } => {
            return quote.contains(&squeeze(subject)) || quote.contains("gitcommit");
        }
        // gh names a merged one by its number alone.
        Fact::PullRequest { url, merged: false } => url,
        Fact::RanAgain { command } => command,
        Fact::Working { doing, .. } => doing,
        _ => return true,
    };
    let words = squeeze(words.trim_end_matches('…'));
    // Either may have been cut to its first characters.
    quote.contains(&words) || (words.contains(&quote) && quote.chars().count() >= LEAST)
}

/// Whether a screen shows the quote, whatever rows and frames it is broken
/// over. A panel at the side may stand between the rows of one sentence, so
/// the rows are also read without it.
fn shows(screen: &[String], quote: &str) -> bool {
    let wanted = squeeze(quote);
    if wanted.is_empty() {
        return true;
    }
    let whole: String = screen.iter().map(|row| squeeze(row)).collect();
    if whole.contains(&wanted) {
        return true;
    }
    let main: String = screen
        .iter()
        .map(|row| squeeze(words::main_column(row)))
        .collect();
    main.contains(&wanted)
}

/// Looks every piece of evidence up again and drops what does not replay: a
/// row whose reason is gone, or a single statement of a row that stands.
/// Returns how many rows were dropped.
pub fn check(report: &mut FullReport, source: &mut impl Source) -> u32 {
    let mut screens = Screens::new(source);
    let mut dropped = 0_u32;
    let rows = std::mem::take(&mut report.rows);
    for mut row in rows {
        let mut reason = true;
        let mut at = 0;
        row.facts.retain(|statement| {
            let holds = screens.holds(statement);
            if at == 0 {
                reason = holds;
            }
            at += 1;
            holds
        });
        if reason && !row.facts.is_empty() {
            report.rows.push(row);
        } else {
            dropped = dropped.saturating_add(1);
            uncount(report, &row);
        }
    }
    report.beside.answered.retain(|one| {
        let (kind, said) = (one.kind.clone(), one.said.clone());
        screens.holds(&Statement {
            fact: Fact::Blocked { kind, said },
            evidence: one.evidence.clone(),
        })
    });
    report.dropped = report.dropped.saturating_add(dropped);
    dropped
}

fn uncount(report: &mut Report, row: &Row) {
    let counts = &mut report.counts;
    let slot = counts.slot(row);
    *slot = slot.saturating_sub(1);
    // Its commits have no evidence left either.
    counts.commits = counts.commits.saturating_sub(row.commits);
    counts.pull_requests = counts.pull_requests.saturating_sub(row.pull_requests);
}

#[cfg(test)]
#[path = "check_tests.rs"]
mod tests;
