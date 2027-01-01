//! The times in the record. How many questions arrived in time is computed
//! from exactly these, so each is compared with the runner's own clock, which
//! is the same as the program's.

use crate::evidence::{Attempt, Evidence, Line, Micros, Span};

use super::super::closing::closers;
use super::super::facts::{ask, episode, result};
use super::Book;

/// Milliseconds by which the two may differ all the same.
const SLACK: u64 = 50;

/// Milliseconds by which wall clock and monotonic clock may drift apart
/// during one start of the program.
const DRIFT: u64 = 500;

impl Book<'_> {
    pub(super) fn times(&mut self) {
        let evidence = self.evidence;
        let slack = slack(evidence);
        for line in &evidence.record {
            let Some(at) = line.number("at_ms") else {
                continue;
            };
            let place = || format!("the {} line of {}:{}", line.event(), line.file, line.number);
            if !self.fits_monotonic(line, at) {
                let text = format!("{}: at_ms and mono_ms do not fit", place());
                self.fault("record_time", None, text);
            }
            let question = episode(evidence, line.text("question"));
            let question = question.map(|episode| episode.question.as_str());
            // The hub writes the lines of a linked host when it hears of them.
            let host = episode(evidence, line.text("question"));
            let is_copy = host.is_some_and(|episode| evidence.is_there(&episode.card.host))
                && matches!(line.event(), "wait" | "resolved" | "resumed" | "proved");
            if let Some((from, to)) = window(evidence, line).filter(|_| !is_copy)
                && (at + slack < ms(evidence, from) || at > ms(evidence, to).saturating_add(slack))
            {
                self.fault("record_time", question, format!("{}: wrong at_ms", place()));
            }
            if line.event() == "wait"
                && let Some(ask) = question.and_then(|question| ask(evidence, question))
                && line
                    .number("seen_ms")
                    .is_none_or(|seen| seen + slack < ms(evidence, ask.called) || seen > at + slack)
            {
                self.fault("record_time", question, "wait: wrong seen_ms");
            }
        }
    }

    /// All lines of one start have the same distance between the two clocks;
    /// the one in the middle stands for it.
    fn fits_monotonic(&self, line: &Line, at: u64) -> bool {
        let distance = |line: &Line| {
            Some(
                line.number("at_ms")?
                    .saturating_sub(line.number("mono_ms")?),
            )
        };
        let own = line.text("epoch");
        let lines = self.evidence.record.iter();
        let mut all: Vec<u64> = lines
            .filter(|line| line.text("epoch") == own)
            .filter_map(distance)
            .collect();
        all.sort_unstable();
        let middle = all.get(all.len() / 2).copied().unwrap_or(at);
        distance(line).is_none_or(|distance| {
            distance.abs_diff(middle) <= DRIFT + self.evidence.clock_moved_ms
        })
    }
}

/// `SLACK`, and what a clock that was set meanwhile accounts for.
pub(super) fn slack(evidence: &Evidence) -> u64 {
    SLACK + evidence.clock_moved_ms
}

pub(super) fn ms(evidence: &Evidence, at: Micros) -> u64 {
    evidence.base_ms.saturating_add(at / 1000)
}

/// Between which moments of the runner the line must have been written.
fn window(evidence: &Evidence, line: &Line) -> Option<(Micros, Micros)> {
    let within = |span: Span| Some((span.from, span.to));
    let known = episode(evidence, line.text("question"));
    let asked = known.and_then(|episode| ask(evidence, &episode.question));
    match line.event() {
        "start" => {
            let starts = evidence.lives.iter().map(|life| life.start);
            nearest(evidence, line, starts).and_then(within)
        }
        "stop" => {
            let stops = evidence.lives.iter().filter_map(|life| life.stop);
            nearest(evidence, line, stops.map(|(_, span)| span)).and_then(within)
        }
        // On disk before anybody can see the question.
        "wait" => Some((asked?.called, known?.seen)),
        "push_sent" if line.number("attempt") != Some(0) => {
            let request = request(evidence, line)?;
            Some((0, request.at))
        }
        "push_result" if line.text("status") == "accepted" => {
            let request = request(evidence, line)?;
            Some((request.at, u64::MAX / 2))
        }
        "answer_received" | "answer_decided" | "committed" | "handed_over" => {
            press(evidence, line).and_then(within)
        }
        "resolved" => {
            let closers = closers(evidence, known?);
            let begin = closers.iter().map(|closer| closer.span.from).min()?;
            Some((begin, u64::MAX / 2))
        }
        // The agent works again from the moment it takes a decision, and its
        // status file says so. The tool may end much later.
        "resumed" => Some((asked?.won?.at, u64::MAX / 2)),
        "proved" => Some((asked?.won?.written?, u64::MAX / 2)),
        "receipt" => {
            let mut receipts = evidence
                .receipts
                .iter()
                .filter(|receipt| receipt.acknowledged);
            let receipt = receipts.find(|receipt| {
                receipt.push == line.text("push") && receipt.event == line.text("seen")
            })?;
            within(receipt.sent)
        }
        "device_paired" => {
            within(super::super::facts::device(evidence, line.text("device"))?.paired)
        }
        "device_revoked" => {
            within(super::super::facts::device(evidence, line.text("device"))?.revoked?)
        }
        _ => None,
    }
}

/// Of several starts or stops the one this line belongs to: they never overlap.
fn nearest(evidence: &Evidence, line: &Line, spans: impl Iterator<Item = Span>) -> Option<Span> {
    let at = line.number("at_ms")?;
    // From the span as a whole: a program may take a while to end.
    spans.min_by_key(|span| {
        let (from, to) = (ms(evidence, span.from), ms(evidence, span.to));
        from.saturating_sub(at).max(at.saturating_sub(to))
    })
}

/// Apple's log about this attempt; with fewer requests than attempts nobody can
/// tell which it was.
fn request<'a>(evidence: &'a Evidence, line: &Line) -> Option<&'a crate::evidence::PushFacts> {
    let number = line.text("push");
    let requests: Vec<_> = evidence
        .pushes
        .iter()
        .filter(|p| p.push == number)
        .collect();
    let attempts = evidence
        .record
        .iter()
        .filter(|other| other.event() == "push_sent" && other.text("push") == number)
        .count();
    let at = usize::try_from(line.number("attempt")?.checked_sub(1)?).ok()?;
    (requests.len() == attempts)
        .then(|| requests.get(at).copied())
        .flatten()
}

/// From the first copy of the press until the last reply.
fn press(evidence: &Evidence, line: &Line) -> Option<Span> {
    let copies: Vec<&Attempt> = evidence
        .attempts
        .iter()
        .filter(|attempt| attempt.envelope.request == line.text("request"))
        .collect();
    // What a killed program had only committed, the next one ends.
    let is_cut = copies.iter().any(|copy| result(copy).is_empty());
    Some(Span {
        from: copies.iter().map(|copy| copy.span.from).min()?,
        to: if is_cut {
            u64::MAX / 2
        } else {
            copies.iter().map(|copy| copy.span.to).max()?
        },
    })
}
