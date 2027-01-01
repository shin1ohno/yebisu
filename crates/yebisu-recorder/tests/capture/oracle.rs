//! Holds a recording against the program's own copy of what it printed.

use crate::{
    host::{Print, ok},
    tape::Tape,
};
use std::{collections::HashSet, fmt, fs};
use yebisu_recall::model::{Entry, Event, Gap, GapCause, Moment, PaintReason};

/// The start of a numbered line: `L`, nine digits, a blank.
const MARK: usize = 11;

#[derive(Debug, Default, PartialEq, Eq)]
pub struct Verdict {
    /// Lines the program printed.
    pub printed: usize,
    /// Of those, lines nowhere in the recording.
    pub lost: usize,
    /// Of those, lines no gap speaks for. This must be 0.
    pub undeclared: usize,
    /// Lines a paint repeats although they were recorded before it.
    pub repeated: usize,
    /// Gaps that say something may be missing, and those that say nothing is.
    pub holes: usize,
    pub covered: usize,
    /// The first of them, when it was attached too late to say that nothing
    /// came before; `holes` does not count it.
    pub late: usize,
    /// Lines recorded otherwise than printed.
    pub wrong: usize,
    /// The numbers of those that are nowhere.
    pub missing: Vec<usize>,
}

/// How well the gaps fit what was lost, by the program's own clock.
#[derive(Debug, Default)]
pub struct Fit {
    /// Lost lines that were printed when no gap says so, and the most
    /// milliseconds one lies outside of them all. The first must be 0.
    pub untimely: usize,
    pub off: u64,
    /// For each open gap that cost lines, in milliseconds: how long before the
    /// first one it begins, and how long after the last one it ends.
    pub before: Vec<u64>,
    pub after: Vec<u64>,
    /// How wide those are that cost none. The one of a terminal that was attached
    /// late is in none of these.
    pub needless: Vec<u64>,
}

/// When each line was printed, by the program's own clock.
pub struct Times(Vec<(usize, u64)>);

impl Times {
    pub fn read(print: &Print) -> Self {
        let times = ok(fs::read_to_string(print.copy.with_added_extension("times")));
        let write = |line: &str| {
            let (first, at) = line.split_once(' ')?;
            Some((first.parse().ok()?, at.parse().ok()?))
        };
        Self(times.lines().filter_map(write).collect())
    }

    pub fn of(&self, line: usize) -> u64 {
        let write = self.0.partition_point(|(first, _)| *first <= line);
        self.0[write.saturating_sub(1)].1
    }
}

/// Holds the gaps against the moments at which the lost lines were printed.
pub fn fit(tape: &Tape, print: &Print, verdict: &Verdict) -> Fit {
    let times = Times::read(print);
    let printed = |line: &usize| times.of(*line);
    let lost: Vec<u64> = verdict.missing.iter().map(printed).collect();
    let gaps = tape.holes();
    let mut fit = Fit::default();
    for at in &lost {
        let off = gaps.iter().map(|gap| {
            let early = gap.from.0.saturating_sub(*at);
            early.max(at.saturating_sub(gap.to.0))
        });
        let off = off.min().unwrap_or(u64::MAX);
        fit.untimely += usize::from(off > 0);
        fit.off = fit.off.max(off);
    }
    for gap in gaps.iter().filter(|gap| tape.late() != Some(**gap)) {
        let inside = lost
            .iter()
            .filter(|at| (gap.from.0..=gap.to.0).contains(*at));
        match (inside.clone().min(), inside.max()) {
            (Some(first), Some(last)) => {
                fit.before.push(first - gap.from.0);
                fit.after.push(gap.to.0 - last);
            }
            _ => fit.needless.push(gap.to.since(gap.from)),
        }
    }
    fit
}

impl fmt::Display for Verdict {
    fn fmt(&self, out: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            out,
            "printed {} lost {} undeclared {} repeated {} wrong {} gaps: {} open, {} covered, {} at the start",
            self.printed,
            self.lost,
            self.undeclared,
            self.repeated,
            self.wrong,
            self.holes,
            self.covered,
            self.late
        )
    }
}

/// Which numbered lines `bytes` hold whole, and how many hold something else.
struct Found {
    lines: Vec<usize>,
    wrong: usize,
    /// The core drew the screen in the middle of this line, after so many
    /// bytes; the rest of it is output.
    begun: Option<(usize, usize)>,
}

/// Checks every numbered line of a recording against the program's copy.
pub fn judge(tape: &Tape, print: &Print) -> Verdict {
    weigh(tape, &ok(fs::read(&print.copy)))
}

fn weigh(tape: &Tape, copy: &[u8]) -> Verdict {
    let copy: Vec<&[u8]> = copy.split_inclusive(|byte| *byte == b'\n').collect();
    let mut verdict = Verdict {
        printed: copy.len(),
        ..Verdict::default()
    };
    // Output is one stream, whatever pieces it came in; a paint interrupts it.
    let mut runs: Vec<(bool, Vec<u8>)> = Vec::new();
    let mut open_gap = HashSet::new();
    for entry in &tape.entries {
        match &entry.event {
            Event::Output(bytes) => match runs.last_mut() {
                Some((false, run)) => run.extend_from_slice(bytes),
                _ => runs.push((false, bytes.clone())),
            },
            Event::Paint { bytes, .. } => runs.push((true, bytes.clone())),
            Event::Gap(gap) if gap.lines == Some(0) => verdict.covered += 1,
            Event::Gap(gap) => {
                if gap.cause == GapCause::BeforeRecording && runs.is_empty() {
                    verdict.late += 1;
                } else {
                    verdict.holes += 1;
                }
                // The gap stands before the paint that follows it.
                open_gap.insert(runs.len());
            }
            _ => {}
        }
    }
    let mut seen = vec![false; copy.len() + 1];
    let mut last = 0;
    let mut declared = false;
    let mut begun = None;
    // The gap of the drawing that is being read, or of one just before it.
    let mut spoken = false;
    // That drawing has shown what follows the hole.
    let mut spent = false;
    for (at, (is_paint, run)) in runs.iter().enumerate() {
        if !is_paint && std::mem::take(&mut spent) {
            declared = false;
        }
        declared |= open_gap.contains(&at);
        // A gap speaks for all of the drawing that follows it: the hole may be
        // in the middle of what the core still had.
        spoken = *is_paint && (spoken || open_gap.contains(&at));
        let mut found = numbered(run, &copy);
        verdict.wrong += found.wrong;
        // Another drawing takes the place of a line that was half drawn: it has the
        // whole line, or that counts as lost.
        let half = std::mem::replace(&mut begun, found.begun);
        if let Some((number, bytes)) = half.filter(|_| !is_paint) {
            if run.starts_with(&copy[number - 1].trim_ascii_end()[bytes..]) {
                found.lines.insert(0, number);
            } else {
                verdict.wrong += 1;
            }
        }
        // Rows of history before the screen.
        let history = run
            .windows(3)
            .position(|window| window == b"\r\n\n")
            .map_or(0, |end| numbered(&run[..end], &copy).lines.len());
        for (row, number) in found.lines.into_iter().enumerate() {
            if *is_paint && row < history && seen[number] {
                verdict.repeated += 1;
            }
            if number > last + 1 && !declared {
                verdict.undeclared += number - last - 1;
                println!(
                    "  silent: lines {} to {} before piece {at} of {}, a paint: {is_paint}",
                    last + 1,
                    number - 1,
                    runs.len()
                );
            }
            if number > last {
                last = number;
                declared = spoken;
                spent |= spoken;
            }
            seen[number] = true;
        }
    }
    declared |= open_gap.contains(&runs.len());
    if last < copy.len() && !declared {
        verdict.undeclared += copy.len() - last;
    }
    verdict.missing = (1..seen.len()).filter(|line| !seen[*line]).collect();
    verdict.lost = verdict.missing.len();
    verdict
}

fn numbered(bytes: &[u8], copy: &[&[u8]]) -> Found {
    let mut found = Found {
        lines: Vec::new(),
        wrong: 0,
        begun: None,
    };
    let mut at = 0;
    while let Some(skip) = bytes[at..].iter().position(|byte| *byte == b'L') {
        at += skip;
        let Some(number) = number(&bytes[at..]) else {
            // The core may draw before even the number is complete.
            let next = found.lines.last().map_or(1, |last| last + 1);
            let end = bytes[at..].iter().position(|byte| *byte == 0x1b);
            if let (Some(line), Some(end)) = (copy.get(next - 1), end)
                && line.starts_with(&bytes[at..at + end])
            {
                found.begun = Some((next, end));
            }
            at += 1;
            continue;
        };
        let expected = copy
            .get(number.wrapping_sub(1))
            .map(|line| line.trim_ascii_end());
        match expected {
            Some(expected) if bytes[at..].starts_with(expected) => {
                found.lines.push(number);
                at += expected.len();
            }
            // Cut off by the end of a stream; the paint behind it has the rest.
            Some(expected) if expected.starts_with(&bytes[at..]) => break,
            Some(expected) => {
                let same = expected
                    .iter()
                    .zip(&bytes[at..])
                    .take_while(|(a, b)| a == b);
                let same = same.count();
                at += same;
                if bytes.get(at) == Some(&0x1b) && found.begun.is_none() {
                    found.begun = Some((number, same));
                } else {
                    found.wrong += 1;
                }
            }
            None => {
                found.wrong += 1;
                at += MARK;
            }
        }
    }
    found
}

fn number(bytes: &[u8]) -> Option<usize> {
    let digits = bytes.get(1..MARK - 1)?;
    (digits.iter().all(u8::is_ascii_digit) && bytes.get(MARK - 1) == Some(&b' '))
        .then(|| std::str::from_utf8(digits).ok()?.parse().ok())?
}

/// What a terminal has made of the program's bytes besides its own line ends.
#[derive(Debug, Default, PartialEq, Eq)]
struct Made {
    /// Line ends with more than one carriage return, which no screen shows, and where
    /// the first of them is.
    twice: usize,
    first: Option<usize>,
    /// The first byte that is otherwise, in the output and in the copy.
    other: Option<(usize, usize)>,
}

fn made(output: &[u8], copy: &[u8]) -> Made {
    let mut made = Made::default();
    let mut at = 0;
    for (wanted, byte) in copy.iter().enumerate() {
        if *byte == b'\n' {
            let start = at;
            at += output[at..]
                .iter()
                .take_while(|byte| **byte == b'\r')
                .count();
            if at == start {
                made.other = Some((at, wanted));
                return made;
            }
            if at > start + 1 {
                made.twice += 1;
                made.first.get_or_insert(start);
            }
        }
        if output.get(at) != Some(byte) {
            made.other = Some((at, wanted));
            return made;
        }
        at += 1;
    }
    if at < output.len() {
        made.other = Some((at, copy.len()));
    }
    made
}

/// The recording holds exactly the program's bytes, the terminal's own line
/// ends apart. Says what is not as it should be.
pub fn is_exact(tape: &Tape, print: &Print) -> bool {
    let (copy, output) = (ok(fs::read(&print.copy)), tape.output());
    let made = made(&output, &copy);
    let around = |bytes: &[u8], at: usize| {
        let (from, to) = (at.saturating_sub(40), (at + 40).min(bytes.len()));
        format!("{:?}", String::from_utf8_lossy(&bytes[from.min(to)..to]))
    };
    if let Some(at) = made.first {
        let around = around(&output, at);
        println!(
            "  {} line ends with two carriage returns, the first {around}",
            made.twice
        );
    }
    if let Some((at, wanted)) = made.other {
        println!(
            "  otherwise from byte {at} of {}: recorded {}, printed {}",
            output.len(),
            around(&output, at),
            around(&copy, wanted)
        );
    }
    // A Mac tries a line feed again that found no room behind its carriage return.
    made.other.is_none() && (made.twice == 0 || cfg!(target_os = "macos"))
}

/// Recordings with one fault each, and what the oracle must say of them.
pub fn accuse() {
    let twice = made(b"a\r\r\nb\r\nc\r\r\n", b"a\nb\nc\n");
    assert_eq!((twice.twice, twice.first, twice.other), (2, Some(1), None));
    for (output, at) in [
        (&b"a\r\nc\r\n"[..], 3),
        (b"a\nb\r\n", 1),
        (b"a\r\n", 3),
        (b"a\r\nb\r\nc", 6),
    ] {
        assert_eq!(made(output, b"a\nb\n").other.map(|other| other.0), Some(at));
    }
    let line = |n: u32| format!("L{n:09} some text of its own {}\r\n", n * 7);
    let lines = |range: std::ops::Range<u32>| range.map(line).collect::<String>();
    let copy = lines(1..101).replace("\r\n", "\n");
    let output = |range| Event::Output(lines(range).into_bytes());
    let gap = |count| {
        Event::Gap(Gap {
            cause: GapCause::Unexplained,
            from: Moment(0),
            to: Moment(0),
            lines: count,
        })
    };
    let paint = |history, screen| Event::Paint {
        reason: PaintReason::AttachedAgain,
        bytes: [lines(history).trim_end(), "\r\n\n\n", &lines(screen)]
            .concat()
            .into_bytes(),
    };
    let verdict = |events: Vec<Event>| {
        let number = |(seq, event)| Entry {
            at: Moment(0),
            seq,
            event,
        };
        let entries = (0..).zip(events).map(number).collect();
        let v = weigh(&Tape::of_entries(entries), copy.as_bytes());
        (v.lost, v.undeclared, v.repeated, v.wrong)
    };
    assert_eq!(verdict(vec![output(1..101)]), (0, 0, 0, 0));
    assert_eq!(
        verdict(vec![output(1..50), output(60..101)]),
        (10, 10, 0, 0)
    );
    assert_eq!(verdict(vec![output(1..90)]), (11, 11, 0, 0));
    let silent = vec![output(1..50), gap(Some(0)), paint(60..70, 70..101)];
    assert_eq!(
        verdict(silent),
        (10, 10, 0, 0),
        "a covered gap declares nothing"
    );
    let honest = vec![output(1..50), gap(None), paint(60..70, 70..101)];
    assert_eq!(verdict(honest), (10, 0, 0, 0));
    let again = vec![output(1..50), gap(None), output(50..60), output(70..101)];
    assert_eq!(
        verdict(again),
        (10, 10, 0, 0),
        "a gap speaks only for what follows it"
    );
    let holey = |count| {
        let paint = paint(40..60, 80..90);
        vec![output(1..50), gap(count), paint, output(90..101)]
    };
    assert_eq!(verdict(holey(None)).1, 0, "a gap speaks for its drawing");
    assert_eq!(verdict(holey(Some(0))).1, 20);
    let after = vec![
        output(1..50),
        gap(None),
        paint(40..60, 60..90),
        output(95..101),
    ];
    assert_eq!(verdict(after).1, 5, "and not for what comes after that");
    let twice = vec![output(1..50), gap(Some(0)), paint(40..60, 60..101)];
    assert_eq!(verdict(twice), (0, 0, 10, 0));
    let cut = |at: usize, rest: &str| {
        let bytes = [&lines(40..49), &line(49)[..at], "\x1b[9;21H"].concat();
        let screen = Event::Paint {
            reason: PaintReason::AttachedAgain,
            bytes: bytes.into_bytes(),
        };
        let after = [rest, &lines(50..101)].concat().into_bytes();
        vec![output(1..40), gap(Some(0)), screen, Event::Output(after)]
    };
    let mut twice = cut(20, "");
    twice.insert(3, paint(1..1, 30..51));
    twice.truncate(4);
    twice.push(output(51..101));
    assert_eq!(
        verdict(twice),
        (0, 0, 0, 0),
        "drawn again before the line ended"
    );
    for at in [1, 5, 20] {
        assert_eq!(
            verdict(cut(at, &line(49)[at..])),
            (0, 0, 0, 0),
            "cut at {at}"
        );
        assert_eq!(
            verdict(cut(at, "another end\r\n")),
            (1, 1, 0, 1),
            "cut at {at}"
        );
    }
    let torn = lines(1..101).replace("of its own 350", "of its oxn 350");
    assert_eq!(
        verdict(vec![Event::Output(torn.into_bytes())]),
        (1, 1, 0, 1)
    );
}
