//! Nights written by hand, so that the right answer is known.

use super::tapes::{Tape, Tapes};
use yebisu_recall::{
    Result,
    model::{
        Entry, Event, Foreground, Gap, GapCause, HostId, Moment, PaintReason, Record, Status,
        TerminalUid,
    },
    report::{self, Fact, FullReport as Report, Known, Outcome, Row, Source, Statement},
};

pub const MINUTE: u64 = 60_000;
/// The night begins at 22:00.
pub const START: u64 = 22 * 60 * MINUTE;
pub const NIGHT: u64 = 8 * 60;

pub fn clock(minute: u64) -> Moment {
    Moment(START + minute * MINUTE)
}

/// One terminal, written event by event; `at` moves its clock.
pub struct Play {
    pub tape: Tape,
    at: Moment,
}

impl Play {
    pub fn new(address: &str, name: Option<&str>, argv: &[&str], minute: u64) -> Self {
        let created = clock(minute);
        let record = Record {
            core: "core".to_owned(),
            session: "default".to_owned(),
            address: address.to_owned(),
            created,
            name: name.map(str::to_owned),
            argv: argv.iter().map(|word| (*word).to_owned()).collect(),
            cwd: "/home/night/project".to_owned(),
            cols: 100,
            rows: 30,
            ..Record::default()
        };
        Self::with(record)
    }

    pub fn with(record: Record) -> Self {
        let uid = TerminalUid::new(
            HostId([9; 16]),
            &record.core,
            &record.address,
            record.created,
        );
        let at = record.created;
        let size = Event::Size {
            cols: record.cols,
            rows: record.rows,
        };
        let mut play = Self {
            tape: Tape {
                known: Known {
                    uid,
                    record: record.clone(),
                    host: "tx1".to_owned(),
                },
                entries: Vec::new(),
            },
            at,
        };
        let paint = Event::Paint {
            reason: PaintReason::Attached,
            bytes: Vec::new(),
        };
        play.event(Event::Record(Box::new(record)))
            .event(size)
            .event(paint);
        play
    }

    pub fn agent(address: &str, name: &str) -> Self {
        let mut play = Self::new(address, Some(name), &["claude"], 0);
        play.status("idle", "");
        play
    }

    pub fn under(mut self, parent: &str) -> Self {
        self.tape.known.record.parent = Some(parent.to_owned());
        let record = self.tape.known.record.clone();
        if let Some(first) = self.tape.entries.first_mut() {
            first.event = Event::Record(Box::new(record));
        }
        self
    }

    pub fn at(&mut self, minute: u64) -> &mut Self {
        self.at = clock(minute);
        self
    }

    pub fn event(&mut self, event: Event) -> &mut Self {
        // Entries a few milliseconds apart, as a program writes them.
        let last = self.tape.entries.last().map_or(self.at, |entry| entry.at);
        self.at = self.at.plus(20).max(last);
        let seq = self.tape.entries.last().map_or(0, |entry| entry.seq + 1);
        self.tape.entries.push(Entry {
            at: self.at,
            seq,
            event,
        });
        self
    }

    /// Prints rows, each on a line of its own.
    pub fn says(&mut self, text: &str) -> &mut Self {
        for row in text.lines() {
            self.event(Event::Output(format!("{row}\r\n").into_bytes()));
        }
        self
    }

    pub fn raw(&mut self, bytes: &[u8]) -> &mut Self {
        self.event(Event::Output(bytes.to_vec()))
    }

    pub fn status(&mut self, state: &str, msg: &str) -> &mut Self {
        self.report(state, None, msg, "")
    }

    pub fn report(&mut self, state: &str, kind: Option<&str>, msg: &str, title: &str) -> &mut Self {
        self.event(Event::Status(Some(Box::new(Status {
            app: "claude-code".to_owned(),
            state: state.to_owned(),
            kind: kind.map(str::to_owned),
            msg: msg.to_owned(),
            title: title.to_owned(),
            ..Status::default()
        }))))
    }

    /// Working with a spinner that moves twice a minute.
    pub fn works(&mut self, from: u64, to: u64, title: &str) -> &mut Self {
        self.at(from).report("working", None, "", title);
        for tick in 0..=(to - from) * 2 {
            self.at = Moment(clock(from).0 + tick * 30_000);
            self.raw(format!("\r\x1b[K✻ Thinking… ({}s)", tick * 30).as_bytes());
        }
        self.raw(b"\r\x1b[K")
    }

    pub fn dialog(&mut self, wants: &str) -> &mut Self {
        self.says("──────────────────────────────────────────────");
        self.says(&format!(
            " Bash command\n\n {wants}\n\n Do you want to proceed?"
        ));
        self.says(" ❯ 1. Yes\n   2. No\n\n tab to amend · esc to cancel")
            .report(
                "blocked",
                Some("permission"),
                &format!("approve Bash: {wants}"),
                "",
            )
    }

    /// An agent's command with its output below it.
    pub fn bash(&mut self, command: &str, output: &str) -> &mut Self {
        let mut rows = output.lines();
        let first = rows.next().unwrap_or("(No output)");
        self.says(&format!("● Bash({command})\n  ⎿  {first}"));
        rows.for_each(|row| {
            self.says(&format!("     {row}"));
        });
        self.says("\n")
    }

    /// The end of a turn: closing words, the footer and an empty input line.
    pub fn done(&mut self, words: &str) -> &mut Self {
        let rule = "─".repeat(60);
        let words = words.replace('\n', "\n  ");
        self.says(&format!("● {words}\n\n✻ Worked for 9m 12s\n"))
            .says(&format!("{rule}\n❯ \n{rule}\n  ? for shortcuts"))
            .status("done", "")
    }

    /// A person types the next task into that line.
    pub fn typed(&mut self, words: &str) -> &mut Self {
        self.raw(b"\x1b[4A\r\x1b[J").says(&format!("❯ {words}\n"))
    }

    pub fn runs(&mut self, argv: &[&str]) -> &mut Self {
        let program = Foreground {
            name: argv.first().copied().unwrap_or_default().to_owned(),
            argv: argv.iter().map(|word| (*word).to_owned()).collect(),
            ..Foreground::default()
        };
        self.event(Event::Foreground(Some(Box::new(program))))
    }

    pub fn ends(&mut self, code: Option<i32>, signal: Option<i32>, reason: &str) -> &mut Self {
        self.event(Event::Status(None)).event(Event::Ended {
            code,
            signal,
            reason: reason.to_owned(),
        })
    }

    pub fn gap(&mut self, cause: GapCause, from: u64, to: u64, lines: Option<u64>) -> &mut Self {
        self.at(to).event(Event::Gap(Gap {
            cause,
            from: clock(from),
            to: clock(to),
            lines,
        }))
    }
}

pub fn tapes(plays: Vec<Play>) -> Tapes {
    Tapes::new(plays.into_iter().map(|play| play.tape).collect())
}

/// The report of a whole night, whose evidence is then looked up once more.
pub fn night(plays: Vec<Play>) -> Report {
    night_of(&mut tapes(plays))
}

pub fn night_of(source: &mut impl Source) -> Report {
    let report = report::full(source, clock(0), clock(NIGHT)).unwrap_or_else(|e| panic!("{e}"));
    let mut again = report.clone();
    assert_eq!(
        report::check(&mut again, source),
        0,
        "evidence that does not replay"
    );
    assert_eq!(again, report);
    let bytes = serde_json::to_vec(&report).unwrap_or_else(|e| panic!("{e}"));
    let back: Result<Report, _> = serde_json::from_slice(&bytes);
    assert_eq!(back.unwrap_or_else(|e| panic!("{e}")), report);
    report
}

pub fn row<'a>(report: &'a Report, task: &str) -> &'a Row {
    report
        .rows
        .iter()
        .find(|row| row.task == task && row.outcome != Outcome::Unwatched)
        .unwrap_or_else(|| {
            let known: Vec<&str> = report.rows.iter().map(|row| row.task.as_str()).collect();
            panic!("no row {task:?} among {known:?}")
        })
}

/// The first fact is the reason for the outcome.
pub fn reason(row: &Row) -> &Fact {
    &statement(row, 0).fact
}

pub fn statement(row: &Row, at: usize) -> &Statement {
    row.facts
        .get(at)
        .unwrap_or_else(|| panic!("no statement {at} in {row:?}"))
}
