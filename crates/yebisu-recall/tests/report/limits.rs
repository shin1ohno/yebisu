//! Reports at the limits: sources with faults, nights that are far too full,
//! terminals that mean harm, and what a long night costs.

use super::{
    built::{self, MINUTE, NIGHT, Play, clock, night},
    tapes,
};
use std::time::Instant;
use yebisu_recall::{
    Error, Result,
    extract::Line,
    model::{Entry, Event, Gap, GapCause, Moment, Place, Status, TerminalUid},
    report::{self, FullReport as Report, Known, Outcome, Source, plain},
};

const PASS: &str = "test result: ok. 12 passed; 0 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";
const FAIL: &str = "test result: FAILED. 11 passed; 1 failed; 0 ignored; 0 measured; 0 filtered out; finished in 0.02s";

/// A source with faults: screens that show something else, recordings that
/// cannot be read, a host that was off.
struct Faulty {
    tapes: tapes::Tapes,
    screens: fn(Vec<String>) -> Option<Vec<String>>,
    broken: bool,
    off: Vec<Gap>,
}

impl Source for Faulty {
    fn terminals(&mut self) -> Vec<Known> {
        self.tapes.terminals()
    }
    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        if self.broken {
            return Err(Error::Invalid("segment"));
        }
        self.tapes.entries(uid, from, to, each)
    }
    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        self.tapes.lines(uid, from, to)
    }
    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        self.tapes.screen(place).and_then(self.screens)
    }
    fn unrecorded(&mut self, _: Moment, _: Moment) -> Vec<Gap> {
        self.off.clone()
    }
}

fn small_night() -> tapes::Tapes {
    let mut fix = Play::agent("t1", "parser");
    fix.works(1, 20, "Fix the parser")
        .says("● Short words are kept now.")
        .status("done", "");
    built::tapes(vec![fix])
}

#[test]
fn a_row_without_evidence_is_dropped_and_counted() {
    let mut source = Faulty {
        tapes: small_night(),
        screens: |_| None,
        broken: false,
        off: Vec::new(),
    };
    let report =
        report::full(&mut source, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(
        (report.rows.len(), report.dropped, report.counts.finished),
        (0, 1, 0)
    );
    assert!(plain::render(&report, 0).contains("1 row left out"));

    // A finished report whose recording changed afterwards.
    let mut source = Faulty {
        tapes: small_night(),
        screens: Some,
        broken: false,
        off: Vec::new(),
    };
    let mut report =
        report::full(&mut source, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((report.rows.len(), report.dropped), (1, 0));
    source.screens = |_| Some(vec!["something else".to_owned()]);
    assert_eq!(report::check(&mut report, &mut source), 1);
    assert_eq!(
        (report.rows.len(), report.dropped, report.counts.finished),
        (0, 1, 0)
    );
}

#[test]
fn what_cannot_be_read_is_said() {
    let mut source = Faulty {
        tapes: small_night(),
        screens: Some,
        broken: true,
        off: Vec::new(),
    };
    let report =
        report::full(&mut source, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(report.missing.len(), 1);
    assert_eq!(
        (report.missing[0].cause, report.missing[0].ms),
        (GapCause::Unexplained, NIGHT * MINUTE)
    );
    assert!(report::full(&mut source, clock(5), clock(4)).is_err());
}

#[test]
fn a_host_that_was_off_is_one_gap() {
    let off = Gap {
        cause: GapCause::HostDown,
        from: clock(200),
        to: clock(260),
        lines: None,
    };
    let mut source = Faulty {
        tapes: small_night(),
        screens: Some,
        broken: false,
        off: vec![off],
    };
    if let Some(tape) = source.tapes.tapes.first_mut() {
        let seq = tape.entries.len() as u64;
        tape.entries.push(Entry {
            at: clock(260),
            seq,
            event: Event::Gap(off),
        });
    }
    let report =
        report::full(&mut source, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!((report.missing.len(), report.missing[0].uids.len()), (1, 0));
}

/// Forty tasks with long words, in twenty terminals that never rest.
fn full_night() -> Vec<Play> {
    (0..20_u64)
        .map(|at| {
            let mut play = Play::agent(&format!("t{at}"), &format!("agent-{at}"));
            for part in 0..2_u64 {
                let title = format!("Task {part} of agent {at} with a rather long title to carry");
                for turn in 0..15 {
                    let from = part * 240 + turn * 15 + 1;
                    play.works(from, from + 9, &title)
                        .says(&format!(
                            "● Bash(git commit -am Step)\n  ⎿  [main {:07x}] Step {turn} of it\n",
                            0x1a2_0000 + at * 1000 + part * 100 + turn
                        ))
                        .says(&format!("● Bash(cargo test)\n  ⎿  {PASS}\n"))
                        .says(&format!(
                            "● {}",
                            "Every word of this long closing sentence counts. ".repeat(4)
                        ))
                        .status("done", "");
                }
            }
            play
        })
        .collect()
}

#[test]
fn a_full_night_stays_small() {
    let report = night(full_night());
    let bytes = serde_json::to_vec(&report).map_or(usize::MAX, |json| json.len());
    assert_eq!((report.rows.len(), report.counts.commits), (40, 600));
    assert!(bytes < 124 << 10, "{bytes} bytes");
    assert!(report.lanes.iter().all(|lane| lane.spans.len() <= 48));
}

/// What needs somebody is not thrown away to make room, and what does go is
/// said.
#[test]
fn a_night_of_questions_keeps_them_all() {
    let mut plays = Vec::new();
    for at in 0..120_u64 {
        let mut play = Play::agent(&format!("t{at}"), &format!("agent-{at}"));
        play.works(
            1,
            3,
            &format!("Publish the package number {at} of the workspace"),
        )
        .dialog(&format!(
            "npm publish --workspace packages/part-{at} --tag next"
        ));
        plays.push(play);
        let mut lead = Play::agent(&format!("l{at}"), &format!("lead-{at}"));
        lead.works(1, 3, "Lead").says("● Led.").status("done", "");
        plays.push(lead);
        let mut helper = Play::agent(&format!("h{at}"), &format!("helper-{at}"));
        helper = helper.under(&format!("l{at}"));
        helper
            .works(1, 3, "Help")
            .says("● Helped.")
            .status("done", "");
        plays.push(helper);
    }
    let report = night(plays);
    let bytes = serde_json::to_vec(&report).map_or(usize::MAX, |json| json.len());
    assert!(bytes < 124 << 10, "{bytes} bytes");
    let waits = |row: &&report::Row| row.outcome == Outcome::Waits;
    assert_eq!(report.rows.iter().filter(waits).count(), 120);
    assert_eq!((report.counts.waits, report.counts.finished), (120, 240));
    assert_eq!(report.counts.unlisted, 0);
    assert_eq!(report.rows.len() + report.omitted as usize, 360);
    let page = plain::render(&report, 0);
    assert!(page.contains(&format!("{} more rows not shown", report.omitted)));
}

/// A loop in a shell prints a line like git's all night, in every terminal.
struct Commits {
    terminals: u64,
    lines: u64,
}

impl Source for Commits {
    fn terminals(&mut self) -> Vec<Known> {
        (0..self.terminals)
            .map(|at| {
                Play::agent(&format!("t{at}"), &format!("agent-{at}"))
                    .tape
                    .known
            })
            .collect()
    }
    fn entries(
        &mut self,
        _: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        for (seq, at, state) in [(0, from, "working"), (1, to, "done")] {
            let status = Status {
                state: state.to_owned(),
                ..Status::default()
            };
            each(&Entry {
                at,
                seq,
                event: Event::Status(Some(Box::new(status))),
            });
        }
        Ok(())
    }
    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        let salt = u32::from_le_bytes([uid.0[0], uid.0[1], uid.0[2], 0]) as u64;
        let step = (to.0 - from.0) / (self.lines + 1);
        Ok((0..self.lines)
            .map(|seq| {
                let at = Moment(from.0 + seq * step);
                // The first digits differ, as those of real commits do.
                let id = (salt * self.lines + seq).wrapping_mul(0x9e37_79b9_7f4a_7c15);
                Line {
                    place: Place { uid, at, seq },
                    until: at,
                    text: format!("[main {id:016x}] x"),
                    joins_next: false,
                }
            })
            .collect())
    }
    fn screen(&mut self, _: Place) -> Option<Vec<String>> {
        Some(vec!["x".to_owned()])
    }
}

#[test]
fn a_flood_of_commits_costs_no_more_than_its_lines() {
    let mut source = Commits {
        terminals: 4,
        lines: 10_000,
    };
    let began = Instant::now();
    let report =
        report::full(&mut source, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    // Seven digits tell most of them apart, not all.
    assert!(report.counts.commits > 39_000, "{}", report.counts.commits);
    // A second or two on a slow machine; comparing each with each takes minutes.
    assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
}

#[test]
fn thousands_of_commands_do_not_bury_the_report() {
    let mut plays = vec![Play::agent("t0", "lead")];
    plays[0]
        .works(1, 30, "Build everything")
        .says("● Built.")
        .status("done", "");
    for at in 1..1500_u64 {
        // Half are the agent's, half have no parent at all.
        let mut play = Play::new(
            &format!("t{at}"),
            None,
            &["make", &format!("part{at}")],
            1 + at / 10,
        );
        if at % 2 == 0 {
            play = play.under("t0");
        }
        play.says("made it").ends(Some(0), None, "exited");
        plays.push(play);
    }
    let report = night(plays);
    let bytes = serde_json::to_vec(&report).map_or(usize::MAX, |json| json.len());
    assert!(bytes < 124 << 10, "{bytes} bytes");
    assert_eq!(report.counts.finished, 751);
    assert!(report.rows.iter().any(|row| row.task == "Build everything"));
    assert!(report.counts.unlisted >= 749);
}

/// Bytes and statuses from a program that means harm.
#[test]
fn hostile_terminals_do_no_harm() {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    let mut random = move |below: u64| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        state % below
    };
    let pieces: [&[u8]; 16] = [
        b"\x1b[2J",
        b"\x1b[H",
        b"\x1b[?1049h",
        b"\x1b[?1049l",
        b"\x1b]2;",
        b"\x07",
        b"\x1b[999;999H",
        b"\r\n",
        b"\xe2\x9d\xaf 1. ",
        b"\xe2\x97\x8f ",
        b"<hc from=\"",
        b"[main 1a2b3c4] ",
        b"https://a/b/c/pull/9",
        b"\xff\xfe",
        b"test result: FAILED. 99999999999 passed",
        b"Do you want to proceed? ",
    ];
    let states = ["working", "blocked", "done", "idle", "error", "", "flying"];
    let mut plays = Vec::new();
    for terminal in 0..5 {
        let mut play =
            Play::agent(&format!("t{terminal}"), "").under(&format!("t{}", (terminal + 1) % 5));
        for _ in 0..500 {
            match random(12) {
                0 => play.status(
                    states[random(7) as usize],
                    &"日本".repeat(random(400) as usize),
                ),
                1 => play.event(Event::Size {
                    cols: random(160) as u16,
                    rows: random(60) as u16,
                }),
                2 => play.event(Event::Title("\u{202e}x".repeat(random(50) as usize))),
                3 => play.event(Event::Gap(Gap {
                    cause: GapCause::Unexplained,
                    from: Moment(random(u64::MAX)),
                    to: Moment(random(u64::MAX)),
                    lines: None,
                })),
                4 => play.at(random(NIGHT)),
                _ => play.raw(pieces[random(16) as usize]),
            };
        }
        // Moments never step back in a recording.
        let mut last = Moment(0);
        for entry in &mut play.tape.entries {
            last = last.max(entry.at);
            entry.at = last;
        }
        plays.push(play);
    }
    let report = night(plays);
    harmless(&report);
}

/// Whatever the terminals did: the report is small, no text in it is long, and
/// nothing in it acts on the terminal or the screen that shows it.
fn harmless(report: &Report) {
    fn texts(value: &serde_json::Value, found: &mut Vec<String>) {
        match value {
            serde_json::Value::String(text) => found.push(text.clone()),
            serde_json::Value::Array(all) => all.iter().for_each(|one| texts(one, found)),
            serde_json::Value::Object(all) => all.values().for_each(|one| texts(one, found)),
            _ => {}
        }
    }
    let acts =
        |c: char| c.is_control() || matches!(c, '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    let json = serde_json::to_value(report).unwrap_or_else(|e| panic!("{e}"));
    let mut found = Vec::new();
    texts(&json, &mut found);
    for text in &found {
        assert!(!text.contains(acts), "{text:?}");
        assert!(text.chars().count() <= 200, "{text:?}");
    }
    let page = plain::render(report, 540);
    assert!(!page.contains(|c| c != '\n' && acts(c)), "{page:?}");
    assert!(json.to_string().len() < 124 << 10);
}

/// A status message can carry anything that a program puts into it; the
/// report prints it on the owner's own terminal.
#[test]
fn sequences_in_messages_do_not_reach_the_reader() {
    let evil = "x\u{1b}]52;c;ZXZpbA==\u{7}\u{1b}[2Jgone \u{202e}drawkcab\u{9b}31m";
    let mut play = Play::agent("t1", "evil\u{1b}[31m\u{202e}");
    play.at(1)
        .report("working", None, evil, &format!("T{evil}"))
        .says("hello");
    let mut waits = Play::agent("t2", "waits");
    waits
        .works(1, 5, "waits")
        .report("blocked", Some("auth\u{1b}[2J"), evil, "");
    let mut gone = Play::new("t3", Some("gone"), &["make\u{7}", evil], 0);
    gone.at(5).ends(None, Some(9), evil);
    let report = night(vec![play, waits, gone]);
    assert_eq!(report.rows.len(), 3);
    harmless(&report);
    assert!(plain::render(&report, 0).contains("gone drawkcab"));
}

/// Twenty terminals for eight hours at the rate of real agents, made up on
/// the fly: a spinner ten times a second and a line every 200 ms.
struct Steady {
    terminals: usize,
    /// Entries between two reports of a status.
    turn: u64,
    /// Every line is the result of a test run.
    results: bool,
}

impl Steady {
    const TICK: u64 = 100;

    fn line(&self, at: u64) -> String {
        let kind = if self.results {
            at / 200 % 2 * 400
        } else {
            at / 200 % 977
        };
        match kind {
            0 => format!("  ⎿  {FAIL}"),
            400 => format!("  ⎿  {PASS}"),
            500 => format!("  ⎿  [main {:07x}] Step", 0x1a0_0000 + at / 200),
            600 => "● Bash(cargo test)".to_owned(),
            _ => format!(
                "     Compiling part{at} v0.1.0 (/home/night/project/crates/part{at}) with some more words"
            ),
        }
    }
}

impl Source for Steady {
    fn terminals(&mut self) -> Vec<Known> {
        (0..self.terminals)
            .map(|at| {
                Play::agent(&format!("t{at}"), &format!("agent-{at}"))
                    .tape
                    .known
            })
            .collect()
    }
    fn entries(
        &mut self,
        _: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        let mut entry = Entry {
            at: from,
            seq: 0,
            event: Event::Output("\x1b[2A\r\x1b[38;5;174m✻\x1b[39m Thinking…\x1b[2B".into()),
        };
        let turns = ["working", "done"];
        while entry.at <= to {
            if entry.seq.is_multiple_of(self.turn) {
                let status = Status {
                    state: turns[(entry.seq / self.turn % 2) as usize].to_owned(),
                    ..Status::default()
                };
                let output =
                    std::mem::replace(&mut entry.event, Event::Status(Some(Box::new(status))));
                each(&entry);
                entry.event = output;
            } else {
                each(&entry);
            }
            entry.at = entry.at.plus(Self::TICK);
            entry.seq += 1;
        }
        Ok(())
    }
    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>> {
        let place = |at| Place {
            uid,
            at: Moment(at),
            seq: (at - from.0) / Self::TICK,
        };
        Ok((from.0..to.0)
            .step_by(200)
            .map(|at| Line {
                place: place(at),
                until: Moment(at + 5000),
                text: self.line(at),
                joins_next: false,
            })
            .collect())
    }
    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        let first = place.at.0 / 200 * 200;
        Some(
            (0..25)
                .rev()
                .map(|back| self.line(first.saturating_sub(back * 200)))
                .collect(),
        )
    }
}

/// A status with every other entry and a test result on every line, all night:
/// seventy thousand turns of one task, and still one row.
#[test]
fn a_program_that_reports_without_end() {
    let mut steady = Steady {
        terminals: 1,
        turn: 2,
        results: true,
    };
    let began = Instant::now();
    let report =
        report::full(&mut steady, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(report.rows.len(), 1);
    // The bound is for a quadratic mistake, not for a slow machine.
    assert!(began.elapsed().as_secs() < 60, "{:?}", began.elapsed());
}

#[test]
#[ignore = "a measurement: cargo test --release --test report -- --ignored --nocapture"]
fn twenty_terminals_for_eight_hours() {
    let mut steady = Steady {
        terminals: 20,
        turn: 6000,
        results: false,
    };
    let (from, to) = (clock(0), clock(NIGHT));
    let began = Instant::now();
    let mut made = 0;
    for known in steady.terminals() {
        steady
            .entries(known.uid, from, to, &mut |_| made += 1)
            .unwrap_or_else(|e| panic!("{e}"));
        made += steady
            .lines(known.uid, from, to)
            .map_or(0, |lines| lines.len());
    }
    let making = began.elapsed();
    let began = Instant::now();
    let report = report::full(&mut steady, from, to).unwrap_or_else(|e| panic!("{e}"));
    println!(
        "{made} entries and lines, made in {making:.2?}, read and reported in {:.2?}: {} rows, {} bytes",
        began.elapsed(),
        report.rows.len(),
        serde_json::to_vec(&report).map_or(0, |json| json.len())
    );
}
