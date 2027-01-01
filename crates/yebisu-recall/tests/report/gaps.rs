//! Nights with holes: what was not recorded is never filled in with guesses.

use super::{
    built::{self, MINUTE, NIGHT, Play, clock, night, night_of, row},
    tapes::Tapes,
};
use yebisu_recall::{
    Result,
    extract::Line,
    model::{Entry, Event, Gap, GapCause, Moment, PaintReason, Place, TerminalUid},
    report::{Fact, Known, Outcome, Source, plain},
};

/// A night of which the recorder's journal knows more than the terminals.
struct Journal(Tapes, Vec<Gap>);

impl Source for Journal {
    fn terminals(&mut self) -> Vec<Known> {
        self.0.terminals()
    }
    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        self.0.entries(uid, from, to, each)
    }
    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        self.0.lines(uid, from, to)
    }
    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        self.0.screen(place)
    }
    fn unrecorded(&mut self, _: Moment, _: Moment) -> Vec<Gap> {
        self.1.clone()
    }
}

fn down(from: u64, to: u64) -> Gap {
    Gap {
        cause: GapCause::RecorderDown,
        from: clock(from),
        to: clock(to),
        lines: None,
    }
}

/// The recorder dies at 01:00 and nobody starts it again. What was at work
/// then is not `still working` in the morning, and nothing was silent.
#[test]
fn a_recorder_that_died_knows_nothing_after_it() {
    let mut docs = Play::agent("t1", "docs");
    docs.works(1, 180, "Write the docs");
    let mut sync = Play::new("t2", Some("sync"), &["rsync", "-a", "a", "b"], 0);
    sync.at(170).says("file 170");
    let mut publish = Play::agent("t3", "publish");
    publish.works(1, 60, "Publish").dialog("npm publish");
    let mut slow = Play::agent("t4", "slow");
    slow.works(1, 100, "Measure");
    let plays = built::tapes(vec![docs, sync, publish, slow]);
    let report = night_of(&mut Journal(plays, vec![down(180, NIGHT)]));
    let minute = |at: Option<Moment>| at.map(|at| at.0 / MINUTE);
    for task in ["Write the docs", "sync", "Publish", "Measure"] {
        let row = row(&report, task);
        assert_eq!(
            minute(row.unknown_since),
            Some(clock(180).0 / MINUTE),
            "{task}"
        );
    }
    let counts = &report.counts;
    assert_eq!((counts.working, counts.unknown, counts.waits), (0, 3, 1));
    let silent = |task: &str| {
        let facts = &row(&report, task).facts;
        facts
            .iter()
            .any(|one| matches!(one.fact, Fact::Silent { .. }))
    };
    assert!(!silent("Write the docs") && !silent("sync"));
    // Eighty recorded minutes without a change.
    assert!(silent("Measure"));
    let text = plain::render(&report, 0);
    for words in [
        "0 still working",
        "3 at work when their recording stopped: docs, sync, slow",
        "AT WORK WHEN THE RECORDING STOPPED",
        "* publish: Publish (claude), since 23:00; not recorded after 01:00",
        "* docs: Write the docs (claude), 22:01 to 01:00 (2 h 59 min); not recorded after 01:00",
    ] {
        assert!(text.contains(words), "{words}\n{text}");
    }
}

/// The recorder is away for two hours, and each terminal has changed when it
/// comes back: nobody knows when.
#[test]
fn an_end_inside_a_gap_has_no_exact_time() {
    let back = |play: &mut Play, words: &str| {
        play.gap(GapCause::RecorderDown, 180, 300, None)
            .event(Event::Paint {
                reason: PaintReason::AttachedAgain,
                bytes: format!("● {words}\r\n\r\n✻ Worked for 9m 12s\r\n").into_bytes(),
            });
    };
    let mut publish = Play::agent("t1", "publish");
    publish.works(1, 170, "Publish").dialog("npm publish");
    back(&mut publish, "Published 2.0.");
    publish.status("done", "");
    let mut crawl = Play::agent("t2", "crawl");
    crawl.works(1, 179, "Crawl");
    crawl
        .gap(GapCause::RecorderDown, 180, 300, None)
        .ends(None, None, "gone");
    // This one ends long after the gap, and its time is exact.
    let mut later = Play::agent("t3", "later");
    later.works(1, 179, "Later");
    back(&mut later, "Reading.");
    later.works(301, 360, "Later").done("Read.");
    let report = night(vec![publish, crawl, later]);
    for (task, outcome, wanted) in [
        ("Publish", Outcome::Finished, Some(clock(180))),
        ("Crawl", Outcome::Stopped, Some(clock(180))),
        ("Later", Outcome::Finished, None),
    ] {
        let row = row(&report, task);
        assert_eq!((row.outcome, row.not_before), (outcome, wanted), "{task}");
    }
    let text = plain::render(&report, 0);
    assert!(
        text.contains("* publish: Publish (claude), 22:01 to between 01:00 and 03:00"),
        "{text}"
    );
}

/// The first night with the recorder: the history of the day comes with the
/// first attach, and none of it is work of the night.
#[test]
fn the_history_of_the_day_is_not_the_nights_work() {
    let mut daily = Play::new("t1", Some("daily"), &["claude"], 0);
    daily.tape.entries.pop();
    let old: String = (0..5)
        .map(|at| {
            format!("● Bash(git commit -am Step)\r\n  ⎿  [main 1a2b3c{at}] Step {at}\r\n\r\n")
        })
        .collect();
    let old = format!("{old}● Bash(pytest)\r\n  ⎿  2 failed, 3 passed in 0.10s\r\n\r\n");
    daily
        .event(Event::Paint {
            reason: PaintReason::Attached,
            bytes: old.into_bytes(),
        })
        .status("idle", "")
        .works(10, 20, "Name the license")
        .done("The license is MIT.");
    let report = night(vec![daily]);
    let row = row(&report, "Name the license");
    assert_eq!((row.outcome, row.commits), (Outcome::Finished, 0));
    assert_eq!(report.counts.commits, 0);
}

/// A gap in the middle of a silence is said with it.
#[test]
fn silence_with_a_hole_is_told_as_such() {
    let mut upload = Play::agent("t1", "upload");
    upload
        .works(1, 30, "Upload")
        .gap(GapCause::RecorderDown, 380, 392, None);
    let report = night(vec![upload]);
    let facts = &row(&report, "Upload").facts;
    assert!(
        facts.iter().any(|one| matches!(
            one.fact,
            Fact::Silent { since, whole: false } if since.0 / MINUTE == clock(30).0 / MINUTE
        )),
        "{facts:?}"
    );
}

/// Every terminal of a night begins a few milliseconds before it is recorded. A
/// line for each would hide the gaps that matter.
#[test]
fn terminals_that_began_just_before_they_were_recorded_share_a_line() {
    let began = |from: u64, ms: u64| {
        Event::Gap(Gap {
            cause: GapCause::BeforeRecording,
            from: clock(from),
            to: Moment(clock(from).0 + ms),
            lines: None,
        })
    };
    let plays = (0..5).map(|number| {
        let mut play = Play::new(&format!("t{number}"), Some("job"), &["job"], 10 * number);
        play.event(began(10 * number, 100 * number + 7))
            .says("done");
        play
    });
    let mut long = Play::new("t9", Some("long"), &["long"], 60);
    long.event(began(60, 1_000)).says("done");
    let report = night(plays.chain([long]).collect());
    let missing = &report.missing;
    assert_eq!(missing.len(), 2, "{missing:?}");
    let late = &missing[0];
    assert!(late.is_late_start() && !missing[1].is_late_start());
    assert_eq!((late.stretches, late.ms, late.uids.len()), (5, 407, 5));
    let text = plain::render(&report, 0);
    assert!(
        text.contains("* 5 terminals began up to 407 ms before they were recorded\n"),
        "{text}"
    );
}
