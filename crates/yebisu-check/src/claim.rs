//! How a claim is judged: its conditions first, then its checks, and silence
//! after the hand did its part.
use crate::{
    catalog::Claim,
    checks::{Check, Lack, Note, Seen, Verdict, words},
    event::{Event, Phase},
};
use std::collections::BTreeSet;

impl Claim {
    /// The claim as the record stands. `settle_ms` is how long yebisu has for
    /// its part once the hand did its own.
    pub fn judge(&self, seen: &Seen<'_>, settle_ms: u64) -> Verdict {
        if seen.has_hole() {
            return Verdict::Pending;
        }
        if let Some(unmet) = self.unmet(seen) {
            return unmet;
        }
        match Verdict::all(self.checks.iter().map(|check| check.judge(seen))) {
            verdict @ Verdict::Fail { .. } => verdict,
            verdict => self.silence(seen, settle_ms).unwrap_or(verdict),
        }
    }

    /// The values its checks only write down.
    pub fn notes(&self, seen: &Seen<'_>) -> Vec<Note> {
        self.checks.iter().flat_map(|c| c.notes(seen)).collect()
    }

    /// The condition that is not a pass. The claim is about something that did
    /// not happen then, so nothing in the record speaks for or against it.
    fn unmet(&self, seen: &Seen<'_>) -> Option<Verdict> {
        self.only_if.iter().find_map(|check| {
            let (why, at) = match check.judge(seen) {
                Verdict::Pass => return None,
                Verdict::Pending => (String::new(), Vec::new()),
                Verdict::Fail { why, at } | Verdict::Undecided { why, at } => {
                    (format!(" ({why})"), at)
                }
            };
            Some(Verdict::undecided(
                format!("not given: {}{why}", words(check)),
                at,
            ))
        })
    }

    /// Whether it names an act after which silence is yebisu's.
    pub(crate) fn names_an_act(&self) -> bool {
        self.only_if.iter().any(Check::is_act)
            || self
                .checks
                .iter()
                .any(|check| check.stimulus().is_some() || check.is_a_round())
    }

    /// Silence is a failure: an app that does nothing after the hand did its
    /// part has failed, also when it wakes up later. So every time nothing
    /// happened for `settle_ms`, the claim is judged as it stood then.
    fn silence(&self, seen: &Seen<'_>, settle_ms: u64) -> Option<Verdict> {
        if !self.names_an_act() {
            return None;
        }
        pauses(seen, settle_ms)
            .into_iter()
            .find_map(|(end, now)| self.gave_nothing(&seen.so_far(end, now)))
    }

    /// Whether nothing came of the round `name` of a cycle, which began at `from`, for as
    /// long as yebisu has for its part. Its other rounds may still be ahead.
    pub(crate) fn is_owed_a_round(
        &self,
        seen: &Seen<'_>,
        settle_ms: u64,
        (name, from): (&str, usize),
    ) -> bool {
        let about = |check: &&Check| matches!(check, Check::InRound { round, .. } if round == name);
        let silent = pauses(seen, settle_ms).into_iter();
        silent.filter(|(end, _)| *end > from).any(|(end, now)| {
            let then = seen.so_far(end, now);
            self.unmet(&then).is_none()
                && self.checks.iter().filter(about).any(|check| {
                    check.judge(&then) == Verdict::Pending
                        && matches!(check.lack(&then), Lack::Effect(_))
                })
        })
    }

    /// What yebisu still owes when a gesture that it does alone is over: there the
    /// app did the hand's part too. A check of the app that never answered owes
    /// nothing.
    pub(crate) fn owed(&self, seen: &Seen<'_>) -> Option<String> {
        if self.unmet(seen).is_some() {
            return None;
        }
        let pending = self.checks.iter();
        pending
            .filter(|check| check.judge(seen) == Verdict::Pending)
            .find_map(|check| match check.lack(seen) {
                Lack::Effect(why) => Some(why),
                Lack::Hand | Lack::Unknown => None,
            })
    }

    /// Why the claim failed by the end of `seen`, where nothing more came.
    fn gave_nothing(&self, seen: &Seen<'_>) -> Option<Verdict> {
        if self.unmet(seen).is_some() {
            return None;
        }
        let acted = self.only_if.iter().any(Check::is_act);
        let mut missing = None;
        for check in &self.checks {
            if check.judge(seen) != Verdict::Pending {
                continue;
            }
            match check.lack(seen) {
                // The hand is not through.
                Lack::Hand => return None,
                Lack::Effect(why) if acted || check.stimulus().is_some() || check.is_a_round() => {
                    missing.get_or_insert(why);
                }
                Lack::Effect(_) | Lack::Unknown => {}
            }
        }
        let last = seen.events.iter().rev().find(|e| !e.event.is_passive());
        missing.map(|why| Verdict::fail(why, last.map(|last| last.seq)))
    }
}

/// The moments when nothing had happened for `settle_ms`, or when the owner said
/// that nothing did: how many events there were, and the time. While yebisu is
/// not on the screen it owes nothing, nor while a practice host keeps its dial waiting.
fn pauses(seen: &Seen<'_>, settle_ms: u64) -> Vec<(usize, u64)> {
    let phase = |event: &Event| match event {
        Event::Lifecycle { phase, .. } => Some(*phase),
        // The owner opened it again; what the process before it was told last
        // is over.
        Event::Launch { .. } => Some(Phase::Active),
        _ => None,
    };
    let mut before = seen.before.iter().rev();
    let mut now = before.find_map(|event| phase(&event.event));
    let mut last = seen.events.first().map_or(seen.now, |event| event.ms);
    let mut found = Vec::new();
    let mut held: BTreeSet<&str> = BTreeSet::new();
    let mut note = |end: usize, ms: u64, last: u64, now: Option<Phase>, held: bool| {
        let there = now.is_none_or(|now| matches!(now, Phase::Active | Phase::Foreground)) && !held;
        // What comes in the very last moment came in time.
        if there && ms.saturating_sub(last) > settle_ms {
            let over = last + settle_ms;
            // What was painted after that came too late.
            let end = seen.events[..end].partition_point(|event| event.ms <= over);
            found.push((end, over));
        }
    };
    for (index, event) in seen.events.iter().enumerate() {
        if event.event == Event::NothingHappened {
            // At once: no time has to pass.
            note(index + 1, last + settle_ms + 1, last, now, false);
            continue;
        }
        if event.event.is_passive() {
            continue;
        }
        note(index, event.ms, last, now, !held.is_empty());
        last = event.ms;
        now = phase(&event.event).or(now);
        match &event.event {
            Event::Host { host, did, .. } if did == "fault slow_dial" => {
                held.insert(host);
            }
            Event::Host { host, did, .. }
                if ["drop", "let_go", "open", "restart"].contains(&did.as_str()) =>
            {
                held.remove(host.as_str());
            }
            Event::Request { host, method, .. } if method == "attach" => {
                held.remove(host.as_str());
            }
            _ => {}
        }
    }
    note(seen.events.len(), seen.now, last, now, !held.is_empty());
    found
}
