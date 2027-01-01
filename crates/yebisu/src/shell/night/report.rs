//! What the Night Report shows: the latest report, the period it is asked
//! for, and the way from a sentence to its evidence.
use super::{
    Above,
    aside::{self, Kind, Part},
    cover,
    names::Names,
    period::Period,
    player::PlayerView,
    text::TextView,
    told::{self, Key, Opens, Told},
    words::{self, Zone},
};
use crate::{
    app::Smoke,
    recordings::{Night, pages::Turn, play::Command},
    shell::scroll_indicator::ScrollIndicator,
};
use gpui::{Context, Window};
use std::{cell::Cell, collections::BTreeSet, ops::Range, rc::Rc, sync::Arc};
use yebisu_recall::{
    model::{Moment, Place, TerminalUid},
    report::{Evidence, FullReport, Outcome, Report},
};

/// A report that ends this long ago is asked for again when it is opened.
const FRESH_MS: u64 = 60_000;

#[derive(Default)]
pub(crate) struct ReportView {
    pub(super) period: Period,
    /// The period asked for last.
    pub(super) asked: Option<(Moment, Moment)>,
    pub(super) night: Option<Arc<Night>>,
    /// All that is said about it.
    pub(super) words: Arc<Words>,
    /// The next one, while a worker puts it into words.
    making: Option<Arc<Night>>,
    /// The sentence that Return opens, by task, once the owner chose one with a
    /// key.
    pub(super) chosen: Option<(usize, Key)>,
    /// The tasks whose every sentence is shown, by terminal and beginning.
    pub(super) open: BTreeSet<(TerminalUid, Moment)>,
    /// The parts at the end that are open.
    pub(super) open_parts: Vec<Kind>,
    /// It is to be brought into view.
    pub(super) reveal: Rc<Cell<bool>>,
    /// The scroll positions, kept while a recording is open above.
    pub(super) main: ScrollIndicator,
    pub(super) side: ScrollIndicator,
}

/// A report in words. A night can have thousands of sentences, so they are made
/// once for each report and away from the UI thread.
#[derive(Debug, Default)]
pub(super) struct Words {
    /// What its terminals are called.
    pub(super) names: Names,
    pub(super) numbers: Vec<Headline>,
    pub(super) groups: Vec<Group>,
    /// Whose tests fail at the end.
    pub(super) tests: Option<String>,
    /// How much was not recorded, and each time that it was so.
    pub(super) gaps: Option<String>,
    pub(super) missing: Vec<(String, Option<String>)>,
    pub(super) tasks: Vec<Told>,
    pub(super) parts: Vec<Part>,
}

impl Words {
    fn of(night: &Night, zone: Zone) -> Self {
        let full = &night.joined;
        let names = Names::of(night, zone);
        Self {
            numbers: headline(full, &names, zone),
            groups: groups(full),
            tests: words::headline::failing_tests(full),
            gaps: words::gaps(full),
            missing: words::headline::interruptions(full)
                .iter()
                .map(|one| words::missing(one, &|uid| names.whole(uid), zone))
                .collect(),
            tasks: told::tell(full, zone),
            parts: aside::parts(night, &names, zone),
            names,
        }
    }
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
    /// The terminals with such a task, each once, and since when or why.
    pub(super) names: Vec<String>,
}

/// The numbers a reader sees first. The usual ones are there at zero too:
/// that nothing failed is worth reading.
pub(super) fn headline(full: &FullReport, known: &Names, zone: Zone) -> Vec<Headline> {
    let counts = &full.counts;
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
        let name = |uid| known.whole(uid);
        let names = words::headline::names(full, (outcome, unknown), &name, zone);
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

    /// Takes the latest report. It is shown as soon as a worker has its words.
    pub(super) fn poll_report(&mut self, cx: &mut Context<Self>) -> bool {
        let night = &mut self.shell.night;
        let (latest, zone) = (night.feed.report(&self.recordings), night.zone);
        let view = &mut night.report;
        let known = view.making.as_ref().or(view.night.as_ref());
        let Some(latest) = latest else {
            let had = known.is_some();
            (view.night, view.making, view.chosen) = (None, None, None);
            view.words = Arc::default();
            return had;
        };
        if known.is_some_and(|known| Arc::ptr_eq(known, &latest)) {
            return false;
        }
        view.making = Some(Arc::clone(&latest));
        let words = cx.background_executor().spawn({
            let latest = Arc::clone(&latest);
            async move { Words::of(&latest, zone) }
        });
        cx.spawn(async move |weak, cx| {
            let words = words.await;
            let _ = weak.update(cx, |this, cx| {
                this.show_report(&latest, words);
                cx.notify();
            });
        })
        .detach();
        false
    }

    fn show_report(&mut self, latest: &Arc<Night>, words: Words) {
        let view = &mut self.shell.night.report;
        // A newer one came meanwhile.
        if view
            .making
            .take_if(|made| Arc::ptr_eq(made, latest))
            .is_none()
        {
            return;
        }
        // The same sentence stays chosen, if it is still there.
        view.chosen = view.chosen.and_then(|(task, key)| {
            let row = view.night.as_ref()?.joined.rows.get(task)?;
            let mut rows = latest.joined.rows.iter();
            let now = rows.position(|one| {
                (one.uid, &one.task, one.outcome) == (row.uid, &row.task, row.outcome)
            })?;
            let (before, after) = (view.words.tasks.get(task)?, words.tasks.get(now)?);
            (after.get(key) == before.get(key)).then_some((now, key))
        });
        view.words = Arc::new(words);
        view.night = Some(Arc::clone(latest));
    }

    fn row_key(&self, task: usize) -> Option<(TerminalUid, Moment)> {
        let night = self.shell.night.report.night.as_ref()?;
        night.joined.rows.get(task).map(|row| (row.uid, row.from))
    }

    /// Whether a task shows each of its sentences.
    pub(super) fn is_task_open(&self, task: usize) -> bool {
        let open = &self.shell.night.report.open;
        self.row_key(task).is_some_and(|key| open.contains(&key))
    }

    pub(super) fn open_task(&mut self, task: usize, open: bool, cx: &mut Context<Self>) {
        let Some(key) = self.row_key(task) else {
            return;
        };
        let view = &mut self.shell.night.report;
        if open {
            view.open.insert(key);
        } else {
            view.open.remove(&key);
        }
        // A chosen sentence that is no more on the screen gives way to the first.
        if let Some((_, key)) = view.chosen.as_mut().filter(|(of, _)| *of == task)
            && let Some(told) = view.words.tasks.get(task)
        {
            let shown = told.shown(open);
            if let Some(first) = shown.first()
                && shown.iter().all(|one| one.key != *key)
            {
                *key = first.key;
            }
            view.reveal.set(true);
        }
        cx.notify();
    }

    pub(super) fn turn_part(&mut self, kind: Kind, cx: &mut Context<Self>) {
        let open = &mut self.shell.night.report.open_parts;
        match open.iter().position(|one| *one == kind) {
            Some(at) => {
                open.remove(at);
            }
            None => open.push(kind),
        }
        cx.notify();
    }

    /// The moment that proves one sentence of the report.
    pub(super) fn open_fact(
        &mut self,
        (task, key): (usize, Key),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let words = Arc::clone(&self.shell.night.report.words);
        let told = words.tasks.get(task).and_then(|told| told.get(key));
        let Some(sentence) = told else {
            return;
        };
        let said = words::clean(&sentence.whole());
        match &sentence.opens {
            Opens::Proof(evidence) => self.open_evidence(evidence, said, window, cx),
            Opens::Moment(uid, at) => {
                self.open_player(*uid, Command::Seek(*at), Some(said), window, cx);
            }
        }
    }

    /// Keys on the report: ↑ and ↓ choose a sentence and Return opens it, → shows all
    /// that its task says and ← the few lines again, the others scroll.
    pub(super) fn report_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        let view = &mut self.shell.night.report;
        match key {
            "up" | "down" => {
                let tasks = view.words.tasks.iter().enumerate();
                let rows = view.night.iter().flat_map(|night| &night.joined.rows);
                let open = rows.map(|row| view.open.contains(&(row.uid, row.from)));
                let facts = tasks.zip(open).flat_map(|((task, told), open)| {
                    let shown = told.shown(open).iter();
                    shown.map(move |one| (task, one.key))
                });
                let facts: Vec<(usize, Key)> = facts.collect();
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
            "left" | "right" => {
                if let Some((task, _)) = view.chosen {
                    self.open_task(task, key == "right", cx);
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
