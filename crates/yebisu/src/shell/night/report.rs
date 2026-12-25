//! What the Night Report shows: the latest report, the period it is asked
//! for, and the way from a sentence to its evidence.
use super::{Above, period::Period, player::PlayerView, text::TextView};
use crate::{
    app::Smoke,
    recordings::{Night, pages::Turn, play::Command},
    shell::scroll_indicator::ScrollIndicator,
};
use gpui::{Context, Window};
use std::{ops::Range, sync::Arc};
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
pub(super) fn headline(report: &Report) -> Vec<Headline> {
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
        let mut names: Vec<String> = Vec::new();
        for row in &report.rows {
            if row.outcome == outcome && row.is_unknown() == unknown {
                let name = super::words::clean(&row.terminal);
                if !names.contains(&name) {
                    names.push(name);
                }
            }
        }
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
        let latest = night.feed.report(&self.recordings);
        let same = match (&latest, &night.report.night) {
            (Some(latest), Some(shown)) => Arc::ptr_eq(latest, shown),
            (None, None) => true,
            _ => false,
        };
        if !same {
            night.report.night = latest;
        }
        !same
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
