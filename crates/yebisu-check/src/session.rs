//! How a session advances. It holds no clock: every call brings the time.
use crate::{
    Error, Result,
    catalog::{Act, Catalog, Gesture, Source},
    checks::{Check, Seen, Verdict, stream},
    event::{Event, KeyPhase, Received, Stamped},
    result::{ClaimResult, Status},
};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// A claim while its gesture runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimProgress {
    pub say: String,
    pub source: Source,
    pub verdict: Verdict,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Standing {
    /// Waiting for the hand, or for an answer.
    Open,
    /// Everything passed; it closes after the quiet time.
    Settled,
    /// A claim failed. The owner repeats the gesture or keeps the failure.
    Failed,
    /// No gesture is left.
    Finished,
}

/// What a session needs to go on after the app was started again.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Saved {
    pub catalog: String,
    pub gesture: String,
    pub attempt: u32,
    pub next_seq: u64,
    pub ms: u64,
    pub results: Vec<ClaimResult>,
    /// The running gesture's events, so a relaunch inside a gesture is part
    /// of it, and the state it started from.
    pub record: Vec<Stamped>,
    pub start: usize,
    /// The cues that fired already; they do not fire again after a relaunch.
    #[serde(default)]
    pub cued: BTreeSet<usize>,
}

/// The attempt that ended last, for input that arrives after its end.
struct Closed {
    /// Its passed claims about received input.
    passed: Vec<ClaimResult>,
    /// All text and keys of the attempt, to recognise what is late.
    texts: String,
}

impl Closed {
    fn knows(&self, what: &Received) -> bool {
        let input = stream::units(what, true).concat();
        !input.is_empty() && self.texts.contains(&input)
    }
}

pub struct Session {
    catalog: Catalog,
    index: usize,
    attempt: u32,
    record: Vec<Stamped>,
    /// Where the running gesture begins in `record`.
    start: usize,
    next_seq: u64,
    ms: u64,
    /// The last event that could still change a verdict.
    touched: u64,
    cued: BTreeSet<usize>,
    /// Set by [`Session::void`]: only the record before it can still fail a
    /// claim, and nothing passes one.
    void: Option<usize>,
    results: Vec<ClaimResult>,
    /// Not saved: the practice hosts end with the process, and what they had
    /// under way with them.
    closed: Option<Closed>,
}

impl Session {
    pub fn new(catalog: Catalog, ms: u64) -> Self {
        let mut session = Self {
            catalog,
            index: 0,
            attempt: 1,
            record: Vec::new(),
            start: 0,
            next_seq: 1,
            ms,
            touched: ms,
            cued: BTreeSet::new(),
            void: None,
            results: Vec::new(),
            closed: None,
        };
        session.begin();
        session
    }

    /// Goes on after a relaunch. The caller's clock starts at zero again, so it
    /// adds [`Self::ms`] of the resumed session to every later time.
    pub fn resume(catalog: Catalog, saved: Saved) -> Result<Self> {
        if saved.catalog != catalog.id {
            return Err(Error::OtherCatalog {
                expected: catalog.id,
                found: saved.catalog,
            });
        }
        let Some(index) = catalog.gestures.iter().position(|g| g.id == saved.gesture) else {
            return Err(Error::Catalog(format!("no gesture {}", saved.gesture)));
        };
        Ok(Self {
            catalog,
            index,
            attempt: saved.attempt,
            start: saved.start.min(saved.record.len()),
            record: saved.record,
            next_seq: saved.next_seq,
            ms: saved.ms,
            touched: saved.ms,
            cued: saved.cued,
            void: None,
            results: saved.results,
            closed: None,
        })
    }

    pub fn saved(&self) -> Option<Saved> {
        Some(Saved {
            catalog: self.catalog.id.clone(),
            gesture: self.gesture()?.id.clone(),
            attempt: self.attempt,
            next_seq: self.next_seq,
            ms: self.ms,
            results: self.results.clone(),
            record: self.record.clone(),
            start: self.start,
            cued: self.cued.clone(),
        })
    }

    /// The latest time the session was told.
    pub fn ms(&self) -> u64 {
        self.ms
    }

    pub fn catalog(&self) -> &Catalog {
        &self.catalog
    }
    pub fn gesture(&self) -> Option<&Gesture> {
        self.catalog.gestures.get(self.index)
    }
    pub fn attempt(&self) -> u32 {
        self.attempt
    }
    /// Gestures behind and in all.
    pub fn position(&self) -> (usize, usize) {
        (self.index, self.catalog.gestures.len())
    }
    pub fn results(&self) -> &[ClaimResult] {
        &self.results
    }
    /// Planned seconds still ahead, the running gesture included.
    pub fn seconds_left(&self) -> u32 {
        self.catalog.gestures[self.index.min(self.catalog.gestures.len())..]
            .iter()
            .map(|gesture| gesture.seconds)
            .sum()
    }

    /// The event the running gesture began with. `new`, `again`, `close` and a
    /// `tick` that closed one record it themselves, so the caller writes it to
    /// the file after each of them: the file has no gaps (`parse_record`).
    pub fn began(&self) -> Option<&Stamped> {
        self.record
            .get(self.start)
            .filter(|event| matches!(event.event, Event::Gesture { .. }))
    }

    /// Records what happened and returns it with its place in the record, for
    /// the file.
    ///
    /// Input that comes before the hand did anything belongs to the attempt
    /// that just ended: it fails that one's claims, which adds results, and
    /// leaves the running gesture alone.
    pub fn push(&mut self, event: Event, ms: u64) -> Stamped {
        self.ms = self.ms.max(ms);
        let stamped = Stamped {
            ms: self.ms,
            seq: self.next_seq,
            event,
        };
        self.next_seq += 1;
        if self.is_late(&stamped.event) {
            self.fail_closed(&stamped);
            return stamped;
        }
        if !passive(&stamped.event) {
            self.touched = self.ms;
        }
        self.record.push(stamped.clone());
        stamped
    }

    fn is_late(&self, event: &Event) -> bool {
        let Event::Received { what, .. } = event else {
            return false;
        };
        self.closed
            .as_ref()
            .is_some_and(|closed| closed.knows(what))
            && !self.record[self.start..]
                .iter()
                .any(|e| causes_input(&e.event))
    }

    fn fail_closed(&mut self, late: &Stamped) {
        let Some(closed) = &mut self.closed else {
            return;
        };
        let input = stream::line(std::slice::from_ref(late), true);
        for passed in closed.passed.drain(..) {
            self.results.push(ClaimResult {
                status: Status::Fail,
                why: format!("a host received {input:?} after the gesture had ended"),
                at: vec![late.seq],
                ms: late.ms,
                ..passed
            });
        }
    }

    /// What the practice hosts have to do now. Each cue fires once an attempt.
    pub fn due(&mut self, ms: u64) -> Vec<Act> {
        self.ms = self.ms.max(ms);
        let Some(gesture) = self.catalog.gestures.get(self.index) else {
            return Vec::new();
        };
        let seen = Seen::new(&self.record, self.start);
        let mut acts = Vec::new();
        for (index, cue) in gesture.cues.iter().enumerate() {
            if self.cued.contains(&index) {
                continue;
            }
            if let Some(hit) = seen.first(&cue.when)
                && self.ms >= seen.events[hit].ms + cue.after_ms
            {
                self.cued.insert(index);
                acts.push(cue.act.clone());
            }
        }
        acts
    }

    pub fn answer(&mut self, question: &str, choice: &str, ms: u64) -> Result<Stamped> {
        let gesture = self.gesture().ok_or(Error::Finished)?;
        let Some(asked) = gesture.questions.iter().find(|q| q.id == question) else {
            return Err(Error::UnknownQuestion(question.to_owned()));
        };
        if !asked.choices.iter().any(|c| c.id == choice) {
            return Err(Error::UnknownChoice {
                question: question.to_owned(),
                choice: choice.to_owned(),
            });
        }
        let event = Event::Answer {
            question: question.to_owned(),
            choice: choice.to_owned(),
        };
        Ok(self.push(event, ms))
    }

    /// Every claim of the running gesture as the record stands.
    pub fn progress(&self) -> Vec<ClaimProgress> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let end = self.void.unwrap_or(self.record.len());
        let seen = Seen::new(&self.record[..end], self.start).at(self.ms);
        let mut claims: Vec<ClaimProgress> = gesture
            .claims
            .iter()
            .map(|claim| ClaimProgress {
                say: claim.say.clone(),
                source: claim.source,
                verdict: Verdict::all(claim.checks.iter().map(|check| check.judge(&seen))),
            })
            .collect();
        if let Some(stray) = stray(gesture, &seen) {
            // Input nobody asked for spoils the attempt as a whole.
            for claim in &mut claims {
                if claim.verdict == Verdict::Pass {
                    claim.verdict = stray.clone();
                }
            }
        }
        if let Some(early) = early(&seen) {
            for claim in &mut claims {
                if !matches!(claim.verdict, Verdict::Fail { .. }) {
                    claim.verdict = early.clone();
                }
            }
        }
        if self.void.is_some() {
            for claim in &mut claims {
                if claim.verdict == Verdict::Pass {
                    claim.verdict = Verdict::Pending;
                }
            }
        }
        claims
    }

    pub fn standing(&self) -> Standing {
        if self.gesture().is_none() {
            return Standing::Finished;
        }
        match Verdict::all(self.progress().into_iter().map(|claim| claim.verdict)) {
            Verdict::Fail { .. } => Standing::Failed,
            Verdict::Pending => Standing::Open,
            Verdict::Pass => Standing::Settled,
        }
    }

    /// Events of this attempt were lost, so it can neither pass nor fail: only
    /// a repetition can.
    pub fn has_hole(&self) -> bool {
        self.record[self.start..]
            .iter()
            .any(|event| matches!(event.event, Event::Lost { .. }))
    }

    /// Closes a settled gesture once nothing happened for its quiet time.
    pub fn tick(&mut self, ms: u64) -> bool {
        self.ms = self.ms.max(ms);
        let quiet = self.gesture().map_or(0, |gesture| gesture.quiet_ms);
        if self.standing() != Standing::Settled || self.ms < self.touched + quiet {
            return false;
        }
        self.close(None);
        true
    }

    /// Ends the gesture as it stands: what was not seen stays `not_observed`,
    /// or `not_possible` with the owner's reason.
    pub fn close(&mut self, impossible: Option<&str>) {
        if self.gesture().is_none() {
            return;
        }
        let open = impossible.map_or((Status::NotObserved, ""), |why| (Status::NotPossible, why));
        self.settle(open);
        self.index += 1;
        self.attempt = 1;
        self.begin();
    }

    /// Keeps this attempt's results and starts the gesture again.
    pub fn again(&mut self) {
        self.settle((Status::NotObserved, ""));
        self.attempt += 1;
        self.begin();
    }

    /// Starts the gesture again after the app itself ended the attempt, by a
    /// crash for example: what was still open failed, for `why`.
    pub fn again_after(&mut self, why: &str) {
        self.settle((Status::Fail, why));
        self.attempt += 1;
        self.begin();
    }

    /// Begins the running gesture once more under the same attempt. What the
    /// app arranged or the owner connected before the hand's turn becomes the
    /// state the gesture starts from, never evidence of it.
    pub fn rebegin(&mut self) {
        self.begin();
    }

    /// Ends the arranging: the owner's turn begins, as in [`Self::rebegin`].
    /// Text, a paste or a key that a host received meanwhile was asked for by
    /// nobody. It stays known and fails the attempt, so a late or doubled
    /// delivery cannot hide between two gestures.
    pub fn hand_over(&mut self) {
        self.begin_keeping(is_input);
    }

    /// The app could not do its part of this attempt. Nothing passes any
    /// more; a claim that failed in the owner's turn (`turn`) before this
    /// stays failed.
    pub fn void(&mut self, turn: bool) {
        self.void = Some(if turn { self.record.len() } else { self.start });
    }

    /// `open` is what becomes of a claim the record shows neither way.
    fn settle(&mut self, open: (Status, &str)) {
        let progress = self.progress();
        let Some(gesture) = self.catalog.gestures.get(self.index) else {
            return;
        };
        let events = &self.record[self.start..];
        let range = (
            events.first().map_or(0, |event| event.seq),
            events.last().map_or(0, |event| event.seq),
        );
        let mut passed = Vec::new();
        for (claim, progress) in gesture.claims.iter().zip(progress) {
            let (status, why, at) = match progress.verdict {
                Verdict::Pass => (Status::Pass, String::new(), Vec::new()),
                Verdict::Fail { why, at } => (Status::Fail, why, at),
                Verdict::Pending => (open.0, open.1.to_owned(), Vec::new()),
            };
            let result = ClaimResult {
                items: claim.items.clone(),
                gesture: gesture.id.clone(),
                attempt: self.attempt,
                say: claim.say.clone(),
                source: claim.source,
                status,
                why,
                at,
                events: range,
                ms: self.ms,
            };
            if status == Status::Pass && claim.checks.iter().any(Check::reads_input) {
                passed.push(result.clone());
            }
            self.results.push(result);
        }
        self.closed = Some(Closed {
            passed,
            texts: texts_of(events),
        });
    }

    fn begin(&mut self) {
        self.begin_keeping(|_| false);
    }

    /// `keep` says which events of the attempt so far stay known besides the
    /// facts.
    fn begin_keeping(&mut self, keep: fn(&Event) -> bool) {
        self.cued.clear();
        self.void = None;
        let kept: Vec<Stamped> = self.record[self.start..]
            .iter()
            .filter(|stamped| keep(&stamped.event))
            .cloned()
            .collect();
        self.record = state_of(std::mem::take(&mut self.record));
        self.record.extend(kept);
        self.record.sort_by_key(|stamped| stamped.seq);
        self.start = self.record.len();
        self.touched = self.ms;
        if let Some(gesture) = self.catalog.gestures.get(self.index) {
            let event = Event::Gesture {
                id: gesture.id.clone(),
                attempt: self.attempt,
            };
            self.push(event, self.ms);
        }
    }
}

/// Events that cannot change what a hand did.
fn passive(event: &Event) -> bool {
    matches!(
        event,
        Event::Gesture { .. }
            | Event::Candidate { .. }
            | Event::Screen { .. }
            | Event::Stall { .. }
    )
}

/// What input has to come from: a host receives nothing by itself.
fn causes_input(event: &Event) -> bool {
    matches!(
        event,
        Event::Key {
            phase: KeyPhase::Down | KeyPhase::Repeat,
            ..
        } | Event::Mark { .. }
            | Event::Commit { .. }
            | Event::Menu { .. }
            | Event::Touch { .. }
    )
}

/// Everything typed, marked, confirmed and received, one text a line.
fn texts_of(events: &[Stamped]) -> String {
    let mut texts = stream::line(events, true);
    for event in events {
        if let Event::Mark { text, .. } | Event::Commit { text, .. } = &event.event {
            texts.push('\n');
            texts.push_str(text);
        }
    }
    texts
}

/// Input that no check of the gesture judges, unless the gesture says its
/// input is free.
fn stray(gesture: &Gesture, seen: &Seen<'_>) -> Option<Verdict> {
    if gesture.free_input {
        return None;
    }
    let checks = || gesture.claims.iter().flat_map(|claim| &claim.checks);
    let stray: Vec<Stamped> = seen
        .events
        .iter()
        .filter(|event| match &event.event {
            Event::Received { what, .. } => !checks().any(|check| check.covers(what)),
            _ => false,
        })
        .cloned()
        .collect();
    (!stray.is_empty()).then(|| {
        Verdict::fail(
            format!(
                "a host received {:?}, which nobody was asked to type",
                stream::line(&stray, true)
            ),
            stray.iter().map(|event| event.seq),
        )
    })
}

/// What a hand sends. A terminal answers queries in raw bytes by itself, and a
/// release belongs to a key that was pressed before.
fn is_input(event: &Event) -> bool {
    match event {
        Event::Received { what, .. } => match what {
            Received::Text(_) | Received::Paste(_) | Received::Image { .. } => true,
            Received::Key { phase, .. } => *phase != KeyPhase::Up,
            Received::Raw(_) => false,
        },
        _ => false,
    }
}

/// Input that arrived while the app still arranged the gesture
/// ([`Session::hand_over`]).
fn early(seen: &Seen<'_>) -> Option<Verdict> {
    let at: Vec<u64> = seen
        .before
        .iter()
        .filter(|event| is_input(&event.event))
        .map(|event| event.seq)
        .collect();
    (!at.is_empty()).then(|| {
        Verdict::fail(
            format!(
                "a host received {:?} before the owner's turn",
                stream::line(seen.before, true)
            ),
            at,
        )
    })
}

/// The last event of every fact, in order: the state the next gesture starts
/// from, without the history that led to it. What was known before events were
/// lost may have changed among them, so it is not known any more.
fn state_of(record: Vec<Stamped>) -> Vec<Stamped> {
    let mut known = BTreeSet::new();
    let mut kept: Vec<Stamped> = record
        .into_iter()
        .rev()
        .take_while(|event| !matches!(event.event, Event::Lost { .. }))
        .filter(|event| fact_key(&event.event).is_some_and(|key| known.insert(key)))
        .collect();
    kept.reverse();
    kept
}

fn fact_key(event: &Event) -> Option<String> {
    Some(match event {
        Event::Geometry { .. } => "geometry".into(),
        Event::Focus { .. } => "focus".into(),
        Event::Keyboard { .. } => "keyboard".into(),
        Event::Lifecycle { .. } => "lifecycle".into(),
        Event::Launch { .. } => "launch".into(),
        Event::Selection { .. } => "selection".into(),
        Event::Clipboard { .. } => "clipboard".into(),
        Event::Link { host, .. } => format!("link {host}"),
        Event::Screen { key, .. } => format!("screen {key}"),
        Event::Mark { .. } | Event::Commit { .. } | Event::Discard { .. } => "composition".into(),
        _ => return None,
    })
}
