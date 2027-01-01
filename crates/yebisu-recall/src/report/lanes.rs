//! The states of a terminal over the night, for a timeline and for the
//! question whether a helper was at work.

use super::{
    Span, State,
    history::History,
    naming,
    tasks::{self, Word},
};
use crate::model::Moment;

/// Spans of one lane; a timeline on a tablet cannot show more.
const MAX_SPANS: usize = 48;

/// Every state from the terminal's first moment to `to`, unabridged.
/// `blind` are the stretches without a recording, in order and apart.
pub(super) fn spans(history: &History, blind: &[(Moment, Moment)], to: Moment) -> Vec<Span> {
    let from = history.from;
    let mut spans = Spans::new(from, history.to);
    let argv = &history.known.record.argv;
    let mut spoke = false;
    let mut at = from;
    let mut state = State::Idle;
    // That no program reports is what a recording begins with.
    let statuses = tasks::statuses(history).skip_while(|(_, status)| status.is_none());
    for (place, status) in statuses {
        let now = match tasks::word(status) {
            Some(Word::Working) => State::Working,
            Some(Word::Blocked) => State::Waits,
            Some(Word::Error) => State::Failed,
            Some(Word::Done | Word::Idle) => State::Idle,
            // The program that reported is gone: nothing works here.
            Some(Word::Gone) => State::Idle,
            None => continue,
        };
        spoke = true;
        spans.paint(at, place.at, state);
        at = place.at.max(from);
        state = now;
    }
    if spoke {
        spans.paint(at, history.to, state);
    }
    if naming::is_shell(argv) {
        foreground(history, &mut spans, spoke);
    } else if !spoke {
        // One with a single task draws nothing before it is done.
        if naming::is_agent(argv) && !naming::is_batch(argv) {
            for stretch in &history.shown {
                spans.paint(stretch.first.at, stretch.last.at, State::Working);
            }
        } else {
            spans.paint(from, history.to, State::Working);
        }
    }
    if history.ended.is_some() && to > history.to {
        spans.0.push(Span(State::Ended, history.to, to));
    }
    spans.cover(blind, State::Gap);
    spans.0
}

/// Programs under a shell count as work, unless an agent among them says
/// better itself.
fn foreground(history: &History, spans: &mut Spans, spoke: bool) {
    let mut open: Option<Moment> = None;
    let standing = history
        .standing
        .foreground
        .as_deref()
        .map(|program| (history.from, Some(program)));
    let programs = standing.into_iter().chain(
        history
            .programs
            .iter()
            .map(|entry| (entry.place.at, entry.program.as_deref())),
    );
    for (at, program) in programs {
        let running = program.is_some_and(|program| {
            !(naming::is_prompt(program) || spoke && naming::is_agent(&program.argv))
        });
        match (running, open) {
            (true, None) => open = Some(at),
            (false, Some(from)) => {
                spans.paint(from, at, State::Working);
                open = None;
            }
            _ => {}
        }
    }
    if let Some(from) = open {
        spans.paint(from, history.to, State::Working);
    }
}

/// Stretches in one state, in order and without holes.
struct Spans(Vec<Span>);

impl Spans {
    fn new(from: Moment, to: Moment) -> Self {
        Self(vec![Span(State::Idle, from, to)])
    }

    /// Sets the state from `from` to `to`, inside what is there.
    fn paint(&mut self, from: Moment, to: Moment, state: State) {
        if to <= from {
            return;
        }
        // Almost always the end of the list is meant.
        let first = self.0.partition_point(|span| span.2 <= from);
        let tail = self.0.split_off(first);
        for span in tail {
            let Span(was, start, end) = span;
            for (part, a, b) in [
                (was, start, end.min(from)),
                (state, start.max(from), end.min(to)),
                (was, start.max(to), end),
            ] {
                if b > a {
                    self.push(Span(part, a, b));
                }
            }
        }
    }

    /// Sets the state of many stretches, in order and apart, in one go.
    fn cover(&mut self, stretches: &[(Moment, Moment)], state: State) {
        let mut stretches = stretches.iter().filter(|(from, to)| to > from).peekable();
        for Span(was, start, end) in std::mem::take(&mut self.0) {
            let mut at = start;
            while at < end {
                // What lies before this stretch concerns nobody any more.
                while stretches.next_if(|(_, to)| *to <= at).is_some() {}
                let (part, until) = match stretches.peek() {
                    Some((from, to)) if *from <= at => (state, end.min(*to)),
                    Some((from, _)) => (was, end.min(*from)),
                    None => (was, end),
                };
                self.push(Span(part, at, until));
                at = until;
            }
        }
    }

    fn push(&mut self, span: Span) {
        match self.0.last_mut() {
            Some(last) if last.0 == span.0 && last.2 == span.1 => last.2 = span.2,
            _ => self.0.push(span),
        }
    }
}

/// The spans of a lane with the shortest given to their neighbours, until at
/// most `most` are left and none is too short to be seen.
pub(super) fn abridged(spans: &[Span], most: usize) -> Vec<Span> {
    let most = most.clamp(1, MAX_SPANS);
    let length = |span: &Span| span.2.since(span.1);
    let night: u64 = spans.iter().map(length).sum();
    let mut shortest = night / 720;
    let mut kept = spans.to_vec();
    loop {
        let mut next: Vec<Span> = Vec::with_capacity(kept.len());
        for span in &kept {
            match next.last_mut() {
                Some(last) if last.0 == span.0 || length(span) < shortest => last.2 = span.2,
                // A short beginning goes to what follows.
                Some(last) if length(last) < shortest && last.1 == kept[0].1 => {
                    *last = Span(span.0, last.1, span.2);
                }
                _ => next.push(*span),
            }
        }
        kept = next;
        if kept.len() <= most {
            return kept;
        }
        shortest = (shortest * 3 / 2).max(1);
    }
}

#[cfg(test)]
#[path = "lanes_tests.rs"]
mod tests;
