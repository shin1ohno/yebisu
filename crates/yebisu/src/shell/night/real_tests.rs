//! The screens on the real store, search and player, fed by a host that
//! serves real segments over a socket: from a letter typed to the recorded
//! screen with the words marked.
use super::{
    Above, Screen,
    fake::ZONE,
    tests::{WIDE, bounds, tap},
};
use crate::{
    app::Smoke,
    recordings::{
        Host as Saved, Recordings, Run,
        play::Picture,
        state::Sync,
        test_support::{HOST, Host, Pad, TARGET, lines, record, uid, until},
    },
};
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use std::sync::Arc;
use yebisu_recall::{
    model::{Moment, Place},
    report::{
        By, Counts, Evidence, Fact, Lane, NamedBy, Outcome, Report, Row, Span, State, Statement,
    },
};

const HOUR: u64 = 3_600_000;
const NOW: Moment = Moment(500_000 * HOUR);
/// A line each second of the last hour, in segments of ten minutes.
const START: Moment = Moment(NOW.0 - HOUR);

/// The host's own words for that hour: line 1200 is the evidence.
fn report() -> Report {
    let at = START.plus(1_201_000);
    Report {
        version: 1,
        from: START,
        to: NOW,
        counts: Counts {
            terminals: 1,
            failed: 1,
            ..Counts::default()
        },
        rows: vec![Row {
            outcome: Outcome::Failed,
            uid: uid(1),
            task: "Free the disk".into(),
            named_by: NamedBy::Title,
            terminal: "terminal 1".into(),
            program: "agent".into(),
            under: None,
            from: START,
            until: at,
            not_before: None,
            unknown_since: None,
            commits: 0,
            pull_requests: 0,
            facts: vec![Statement {
                fact: Fact::Exited { code: 1 },
                evidence: Evidence {
                    place: Place {
                        uid: uid(1),
                        at,
                        // Three entries open each segment of 600 lines.
                        seq: 2 * 603 + 3,
                    },
                    quote: "容量不足 line 1200".into(),
                    by: By::Screen,
                },
            }],
        }],
        lanes: vec![Lane {
            uid: uid(1),
            terminal: "terminal 1".into(),
            host: "host".into(),
            under: None,
            spans: vec![Span(State::Working, START, NOW)],
        }],
        ..Report::default()
    }
}

pub(super) struct Rig<'a> {
    pub(super) view: Entity<Smoke>,
    pub(super) cx: &'a mut VisualTestContext,
    pub(super) pad: Pad,
}

impl Rig<'_> {
    /// Draws until `ready`, as the 33 ms poll does in the app.
    pub(super) fn wait(&mut self, what: &str, ready: impl Fn(&Smoke) -> bool) {
        let (view, cx) = (self.view.clone(), &mut *self.cx);
        until(what, || {
            view.update(cx, |this, cx| this.poll_night(cx));
            cx.run_until_parked();
            view.read_with(cx, |this, _| ready(this))
        });
    }

    /// The picture of the open player once it shows a quote.
    pub(super) fn marked(&mut self) -> Arc<Picture> {
        self.wait("the marked words are on the screen", |this| {
            picture(this).is_some_and(|picture| !picture.marks.is_empty())
        });
        self.view
            .read_with(self.cx, |this, _| picture(this).cloned())
            .unwrap_or_else(|| panic!("no picture"))
    }
}

pub(super) fn picture(this: &Smoke) -> Option<&Arc<Picture>> {
    match &this.shell.night.above {
        Some(Above::Player(player)) => player.picture.as_ref(),
        _ => None,
    }
}

/// The words in the marked cells of the lines that hold `line`, which is on
/// the screen once.
fn words(picture: &Picture, line: &str) -> String {
    let frame = &picture.frame;
    let holds = |row: u16| {
        let start = usize::from(row) * usize::from(frame.width);
        let cells = &frame.cells[start..start + usize::from(frame.width)];
        let text: String = cells.iter().map(|cell| cell.symbol.as_str()).collect();
        text.trim_end() == line
    };
    picture
        .marks
        .iter()
        .filter(|mark| holds(mark.row))
        .flat_map(|mark| {
            let row = usize::from(mark.row) * usize::from(frame.width);
            mark.columns
                .clone()
                .map(move |column| row + usize::from(column))
        })
        .filter_map(|cell| frame.cells.get(cell))
        .map(|cell| cell.symbol.as_str())
        .collect()
}

fn rig(cx: &mut TestAppContext) -> Rig<'_> {
    let host = Host::new(HOST, NOW);
    host.add_segments(
        uid(1),
        &record(HOST, uid(1), START, 1000, 600, &lines("容量不足", 3600)),
    );
    let report = serde_json::to_value(report()).unwrap_or_else(|e| panic!("{e}"));
    host.set_report(report);
    rig_on(cx, Pad::new(&[(TARGET, &host)]), NOW)
}

/// The recordings of an app that knows one host, as its poll tells them.
pub(super) fn started(pad: &Pad) -> Recordings {
    let mut recordings = pad.start();
    let saved = Saved {
        target: TARGET.into(),
        name: "host".into(),
    };
    recordings.reconcile(&[saved], None, Run::On);
    recordings
}

/// The app with the recordings of an iPad.
pub(super) fn rig_on(cx: &mut TestAppContext, pad: Pad, now: Moment) -> Rig<'_> {
    let recordings = started(&pad);
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(WIDE.0), px(WIDE.1)));
    view.update(cx, |this, _| {
        this.recordings = recordings;
        this.shell.night.now = Some(now);
        this.shell.night.zone = ZONE;
    });
    Rig { view, cx, pad }
}

pub(super) fn open(rig: &mut Rig<'_>, screen: Screen) {
    let view = rig.view.clone();
    rig.cx.update(|window, cx| {
        view.update(cx, |this, cx| assert!(this.open_night(screen, window, cx)));
    });
    rig.wait("the host is synced", |this| {
        let state = this.recordings.state();
        state
            .hosts
            .first()
            .is_some_and(|host| host.sync == Sync::UpToDate)
    });
}

#[gpui::test]
fn a_word_typed_leads_to_its_screen(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut rig = rig(cx);
    open(&mut rig, Screen::Search);
    rig.cx.simulate_input("容量不足 line 17");
    rig.wait("the search is done", |this| {
        let search = &this.shell.night.search;
        !search.waiting() && search.found.as_ref().is_some_and(|found| found.complete)
    });
    let hits = rig
        .view
        .read_with(rig.cx, |this, _| this.shell.night.search.rows.len());
    // 17, 170 to 179 and 1700 to 1799.
    assert_eq!(hits, 111);
    tap(rig.cx, "night-hit-0");
    let shown = rig.marked();
    // The newest hit is the newest line, and older ones stand above it.
    assert_eq!(words(&shown, "容量不足 line 1799"), "容量不足 line 17");
    let first = super::stage::newest(&shown, "容量不足 line 17");
    assert_eq!(first, shown.marks.len() - 1);
    assert!(shown.hole.is_none());
    rig.cx.run_until_parked();
    assert!(rig.cx.debug_bounds("night-stage").is_some());

    // The time line drags the real player: the start of the hour is empty.
    let line = bounds(rig.cx, "night-timeline");
    super::tests::finger(
        rig.cx,
        gpui::TouchPhase::Started,
        line.left().into(),
        line.center().y.into(),
    );
    super::tests::finger(
        rig.cx,
        gpui::TouchPhase::Ended,
        line.left().into(),
        line.center().y.into(),
    );
    rig.wait("the start is on the screen", |this| {
        picture(this).is_some_and(|picture| picture.at.since(START) < 2_000)
    });
}

#[gpui::test]
fn a_sentence_of_the_report_leads_to_its_screen(cx: &mut TestAppContext) {
    cx.executor().allow_parking();
    let mut rig = rig(cx);
    open(&mut rig, Screen::Report);
    rig.wait("the report is here", |this| {
        let night = this.shell.night.report.night.as_ref();
        night.is_some_and(|night| night.joined.rows.len() == 1)
    });
    rig.cx.run_until_parked();
    tap(rig.cx, "night-fact-0-0");
    let shown = rig.marked();
    assert_eq!(words(&shown, "容量不足 line 1200"), "容量不足 line 1200");
}
