//! What the Night Report shows: the latest report, the period it is asked
//! for, and the way from a sentence to its evidence.
use super::{
    Above, cover, names::Names, period::Period, player::PlayerView, text::TextView, words,
};
use crate::{
    app::Smoke,
    recordings::{Night, pages::Turn, play::Command},
    shell::scroll_indicator::ScrollIndicator,
};
use gpui::{Context, Window};
use std::{cell::Cell, ops::Range, rc::Rc, sync::Arc};
use yebisu_recall::{
    model::{Moment, Place, TerminalUid},
    report::{Evidence, Outcome, Report},
};

/// A report that ends this long ago is asked for again when it is opened.
const FRESH_MS: u64 = 60_000;

#[derive(Default)]
pub(crate) struct ReportView {
    pub(super) period: Period,
    /// The period asked for last.
    pub(super) asked: Option<(Moment, Moment)>,
    pub(super) night: Option<Arc<Night>>,
    /// What its terminals are called.
    pub(super) names: Names,
    /// The sentence that Return opens, by task and number, once the owner chose
    /// one with a key.
    pub(super) chosen: Option<(usize, usize)>,
    /// It is to be brought into view.
    pub(super) reveal: Rc<Cell<bool>>,
    /// The scroll positions, kept while a recording is open above.
    pub(super) main: ScrollIndicator,
    pub(super) side: ScrollIndicator,
}

/// Rows of one outcome that follow each other.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Group {
    pub(super) outcome: Outcome,
    pub(super) unknown: bool,
    pub(super) rows: Range<usize>,
}

pub(super) fn groups(report: &Report) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for (index, row) in report.rows.iter().enumerate() {
        let (outcome, unknown) = (row.outcome, row.is_unknown());
        match groups.last_mut() {
            Some(last) if last.outcome == outcome && last.unknown == unknown => {
                last.rows.end = index + 1;
            }
            _ => groups.push(Group {
                outcome,
                unknown,
                rows: index..index + 1,
            }),
        }
    }
    groups
}

/// One line of the headline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Headline {
    pub(super) outcome: Outcome,
    pub(super) unknown: bool,
    pub(super) count: u32,
    /// The terminals with such a task, each once.
    pub(super) names: Vec<String>,
}

/// The numbers a reader sees first. The usual ones are there at zero too:
/// that nothing failed is worth reading.
pub(super) fn headline(report: &Report, known: &Names) -> Vec<Headline> {
    let counts = &report.counts;
    [
        (Outcome::Unwatched, false, counts.unwatched),
        (Outcome::Waits, false, counts.waits),
        (Outcome::Failed, false, counts.failed),
        (Outcome::Stopped, false, counts.stopped),
        (Outcome::Ended, false, counts.ended),
        (Outcome::Finished, false, counts.finished),
        (Outcome::Working, false, counts.working),
        (Outcome::Working, true, counts.unknown),
    ]
    .into_iter()
    .filter(|(outcome, unknown, count)| *count > 0 || !(*unknown || *outcome == Outcome::Ended))
    .map(|(outcome, unknown, count)| {
        let mut uids: Vec<TerminalUid> = Vec::new();
        for row in &report.rows {
            let counts = row.outcome == outcome && row.is_unknown() == unknown;
            if counts && !uids.contains(&row.uid) {
                uids.push(row.uid);
            }
        }
        let names = uids.into_iter().map(|uid| known.whole(uid)).collect();
        Headline {
            outcome,
            unknown,
            count,
            names,
        }
    })
    .collect()
}

impl Smoke {
    /// Asks the hosts for the chosen period, unless that was just done.
    pub(super) fn ask_for_report(&mut self, again: bool) {
        let night = &mut self.shell.night;
        let now = night.now();
        let (from, to) = night.report.period.bounds(&night.diary.used, now);
        let fresh = night.report.asked.is_some_and(|(asked, end)| {
            now.since(end) < FRESH_MS && from.0.abs_diff(asked.0) < FRESH_MS
        });
        if fresh && !again {
            return;
        }
        night.report.asked = Some((from, to));
        night.feed.request_report(&self.recordings, from, to);
    }

    pub(super) fn choose_period(&mut self, period: Period, cx: &mut Context<Self>) {
        self.shell.night.report.period = period;
        self.ask_for_report(true);
        cx.notify();
    }

    pub(super) fn poll_report(&mut self) -> bool {
        let night = &mut self.shell.night;
        let (latest, zone) = (night.feed.report(&self.recordings), night.zone);
        let same = match (&latest, &night.report.night) {
            (Some(latest), Some(shown)) => Arc::ptr_eq(latest, shown),
            (None, None) => true,
            _ => false,
        };
        if !same {
            let view = &mut night.report;
            // The same sentence stays chosen, if it is still there.
            let chosen = view.chosen.and_then(|(task, fact)| {
                let row = view.night.as_ref()?.joined.rows.get(task)?;
                let rows = &latest.as_ref()?.joined.rows;
                let task = rows.iter().position(|one| {
                    (one.uid, &one.task, one.outcome) == (row.uid, &row.task, row.outcome)
                })?;
                (rows[task].facts.get(fact) == row.facts.get(fact)).then_some((task, fact))
            });
            view.chosen = chosen;
            view.names = latest
                .as_ref()
                .map(|night| Names::of(night, zone))
                .unwrap_or_default();
            view.night = latest;
        }
        !same
    }

    /// The moment that proves one sentence of the report.
    pub(super) fn open_fact(
        &mut self,
        (task, fact): (usize, usize),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let night = &self.shell.night;
        let report = night.report.night.as_ref().map(|night| &night.joined);
        let row = report.and_then(|report| report.rows.get(task));
        let Some(statement) = row.and_then(|row| row.facts.get(fact)).cloned() else {
            return;
        };
        let said = words::said(&statement.fact, night.zone);
        self.open_evidence(&statement.evidence, said, window, cx);
    }

    /// Keys on the report: the arrows choose a sentence and Return opens it, the
    /// others scroll.
    pub(super) fn report_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let view = &mut self.shell.night.report;
        match key {
            "up" | "down" => {
                let rows = view.night.iter().flat_map(|night| &night.joined.rows);
                let facts = rows
                    .enumerate()
                    .flat_map(|(task, row)| (0..row.facts.len()).map(move |fact| (task, fact)));
                let facts: Vec<(usize, usize)> = facts.collect();
                let now = view
                    .chosen
                    .and_then(|chosen| facts.iter().position(|fact| *fact == chosen));
                let next = match (now, key) {
                    (None, _) => 0,
                    (Some(now), "up") => now.saturating_sub(1),
                    (Some(now), _) => (now + 1).min(facts.len().saturating_sub(1)),
                };
                view.chosen = facts.get(next).copied();
                view.reveal.set(true);
                if next == 0 {
                    // What stands above the first one is seen too.
                    cover::scroll_by(view.main.handle(), cover::Way::Home);
                }
            }
            "enter" => {
                if let Some(chosen) = view.chosen {
                    self.open_fact(chosen, window, cx);
                }
            }
            key => {
                if let Some(way) = cover::Way::of(key) {
                    cover::scroll_by(view.main.handle(), way);
                }
            }
        }
        cx.notify();
    }

    /// The moment that proves a sentence, with its words marked.
    pub(super) fn open_evidence(
        &mut self,
        evidence: &Evidence,
        said: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let quote = (!evidence.quote.is_empty()).then(|| Arc::from(evidence.quote.as_str()));
        self.open_player(
            evidence.place.uid,
            Command::SeekPlace {
                place: evidence.place,
                quote: quote.clone(),
            },
            Some(said),
            window,
            cx,
        );
    }

    /// Opens a recording above the screen it was chosen on.
    pub(super) fn open_player(
        &mut self,
        uid: TerminalUid,
        first: Command,
        said: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let night = &mut self.shell.night;
        let reel = night.feed.player(&self.recordings, uid);
        night.above = Some(Above::Player(Box::new(PlayerView::new(reel, first, said))));
        self.focus_night(window, cx);
        self.poll_night(cx);
        cx.notify();
    }

    /// Opens a recording as text around a place.
    pub(super) fn open_text(
        &mut self,
        place: Place,
        quote: Option<Arc<str>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let night = &mut self.shell.night;
        let book = night.feed.pages(&self.recordings, place.uid);
        night.above = Some(Above::Text(Box::new(TextView::new(
            book,
            Turn::Around { place, quote },
        ))));
        self.focus_night(window, cx);
        self.poll_night(cx);
        cx.notify();
    }
}

#[cfg(test)]
#[path = "report_tests.rs"]
mod tests;
