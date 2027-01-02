//! How a session advances. It holds no clock: every call brings the time.
use crate::{
    Error, Result,
    catalog::{Act, Catalog, Claim, Gesture, Hint, Question, Source},
    checks::{Check, Moment, Note, Seen, Verdict, cycle::Told, is_asked, stream},
    event::{Event, Received, Stamped},
    result::{ClaimResult, Status, not_reached},
};
use serde::{Deserialize, Serialize};
use std::{cell::OnceCell, collections::BTreeSet};

mod away;
mod back;
mod carry;
mod cycle;
mod kept;
mod pace;
mod unsettled;
pub use back::After;
use carry::{early, state_of, stray, texts_of};
pub use cycle::{Asked, Turned, signs};
pub use pace::Pace;
pub use unsettled::Unsettled;

/// Every check of the app alone has its own end. One that says nothing so long
/// after the planned time does not come any more.
const ALONE_GRACE_MS: u64 = 10_000;

/// A claim while its gesture runs.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClaimProgress {
    pub say: String,
    pub source: Source,
    pub verdict: Verdict,
    /// What a claim that passed wrote down.
    pub notes: Vec<Note>,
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
    /// The app could not do its part: see [`Session::void`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub void: Option<usize>,
    /// Where the session goes on after a gesture that it went back to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<After>,
    #[serde(default)]
    pub pace: Pace,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub kept: Vec<Moment>,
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
    /// The running gesture with the word of this attempt, when it has words.
    said: Option<Gesture>,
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
    after: Option<After>,
    pace: Pace,
    results: Vec<ClaimResult>,
    /// What gestures behind left for those ahead.
    kept: Vec<Moment>,
    /// The round of a cycle that the app sets up now, and since when. Not saved: after
    /// a relaunch it is set up anew.
    arranging: Option<(usize, u64)>,
    /// The rounds of a cycle as the record stands, until that or the time changes.
    told: OnceCell<Told>,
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
            said: None,
            record: Vec::new(),
            start: 0,
            next_seq: 1,
            ms,
            touched: ms,
            cued: BTreeSet::new(),
            void: None,
            after: None,
            pace: Pace::default(),
            results: Vec::new(),
            kept: Vec::new(),
            arranging: None,
            told: OnceCell::new(),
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
        let gesture = catalog.gestures.get(index);
        Ok(Self {
            said: gesture.and_then(|gesture| gesture.in_attempt(saved.attempt)),
            catalog,
            index,
            attempt: saved.attempt,
            start: saved.start.min(saved.record.len()),
            record: saved.record,
            next_seq: saved.next_seq,
            ms: saved.ms,
            touched: saved.ms,
            cued: saved.cued,
            void: saved.void,
            after: saved.after,
            pace: saved.pace,
            results: saved.results,
            kept: saved.kept,
            arranging: None,
            told: OnceCell::new(),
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
            void: self.void,
            after: self.after.clone(),
            pace: self.pace,
            kept: self.kept.clone(),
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
        let said = self.said.as_ref();
        said.or_else(|| self.catalog.gestures.get(self.index))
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
        self.clock(ms);
        self.pace.arrive(self.ms);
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
        if !stamped.event.is_passive() {
            self.touched = self.ms;
        }
        self.record.push(stamped.clone());
        self.forget();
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
                .any(|e| e.event.causes_input())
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
        self.clock(ms);
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let seen = Seen::new(&self.record, self.start);
        let mut fired = Vec::new();
        let mut acts = Vec::new();
        for (index, cue) in gesture.cues.iter().enumerate() {
            if self.cued.contains(&index) {
                continue;
            }
            if let Some(hit) = seen.first(&cue.when)
                && self.ms >= seen.events[hit].ms + cue.after_ms
            {
                fired.push(index);
                acts.push(cue.act.clone());
            }
        }
        self.cued.extend(fired);
        acts
    }

    pub fn answer(&mut self, question: &str, choice: &str, ms: u64) -> Result<Stamped> {
        let gesture = self.gesture().ok_or(Error::Finished)?;
        let Some(asked) = gesture.questions.iter().find(|q| q.id == question) else {
            return Err(Error::UnknownQuestion(question.to_owned()));
        };
        if !is_asked(&self.seen(gesture), asked) {
            // The owner would speak of something that is not there any more.
            return Err(Error::NotAsked(question.to_owned()));
        }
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

    /// The questions of the running gesture that can be answered now.
    pub fn asked(&self) -> Vec<&Question> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let seen = self.seen(gesture);
        let questions = gesture.questions.iter();
        questions.filter(|one| is_asked(&seen, one)).collect()
    }

    /// The owner did the part of the hand and saw nothing come of it: what is
    /// missing fails now, without waiting any longer.
    pub fn nothing_happened(&mut self, ms: u64) -> Stamped {
        self.push(Event::NothingHappened, ms)
    }

    fn seen<'a>(&'a self, gesture: &'a Gesture) -> Seen<'a> {
        let end = self.void.unwrap_or(self.record.len());
        let seen = Seen::new(&self.record[..end], self.start)
            .at(self.ms)
            .of(&gesture.questions, gesture.quiet())
            .after(&self.kept)
            .in_cycle(gesture.cycle.as_ref());
        let cycle = gesture.cycle.as_ref();
        seen.with_rounds(cycle.map(|cycle| self.told.get_or_init(|| Told::new(&seen, cycle))))
    }

    /// The time it is by the caller's clock.
    fn clock(&mut self, ms: u64) {
        self.ms = self.ms.max(ms);
        self.told.take();
    }

    /// Whether what the running stage waits for is so by now. Only what was recorded
    /// after the event `since` tells: before that the app may have been closed, and the
    /// owner may have taken the keyboard off meanwhile.
    pub fn is_ready(&self, since: u64) -> bool {
        let stage = self.gesture().map(|gesture| gesture.stage.as_str());
        let stage = stage.and_then(|id| self.catalog.stage(id));
        let Some(ready) = stage.and_then(|stage| stage.ready_when.as_ref()) else {
            return false;
        };
        let began = self.began().map(|began| began.seq);
        let told = |event: &&Stamped| event.seq > since || Some(event.seq) == began;
        let record: Vec<Stamped> = self.record.iter().filter(told).cloned().collect();
        let start = record.iter().position(|event| Some(event.seq) == began);
        let seen = Seen::new(&record, start.unwrap_or(0)).at(self.ms);
        ready.judge(&seen) == Verdict::Pass
    }

    /// The hints of the running gesture that stand now.
    pub fn hints(&self) -> Vec<&Hint> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let seen = self.seen(gesture);
        let stands = |hint: &&Hint| {
            let began = match &hint.when {
                Some(when) => seen.hits(when).last().copied(),
                None => Some(0),
            };
            let ends = hint.until.as_ref().map(|until| seen.hits(until));
            began.is_some_and(|began| !ends.iter().flatten().any(|end| *end > began))
        };
        gesture.hints.iter().filter(stands).collect()
    }

    /// The step of the running gesture that comes next: the first that the record does
    /// not show as done. `None` where nothing says when the first one is.
    pub fn step(&self) -> Option<usize> {
        let gesture = self.gesture()?;
        gesture.steps.first()?.done.as_ref()?;
        let seen = self.seen(gesture);
        let done = gesture.steps.iter().take_while(|step| {
            let done = step.done.as_ref();
            done.is_some_and(|done| seen.first(done).is_some())
        });
        Some(done.count().min(gesture.steps.len() - 1))
    }

    /// Every claim of the running gesture as the record stands.
    pub fn progress(&self) -> Vec<ClaimProgress> {
        let Some(gesture) = self.gesture() else {
            return Vec::new();
        };
        let seen = self.seen(gesture);
        let mut claims: Vec<ClaimProgress> = gesture
            .claims
            .iter()
            .map(|claim| {
                let mut verdict = claim.judge(&seen, gesture.settle_ms);
                self.excuse(gesture, &mut verdict);
                ClaimProgress {
                    say: claim.say.clone(),
                    source: claim.source,
                    verdict,
                    notes: Vec::new(),
                }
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
        // What was written down counts only with the claim.
        for (progress, claim) in claims.iter_mut().zip(&gesture.claims) {
            if progress.verdict == Verdict::Pass {
                progress.notes = claim.notes(&seen);
            }
        }
        claims
    }

    pub fn standing(&self) -> Standing {
        if self.gesture().is_none() {
            return Standing::Finished;
        }
        // One that an earlier gesture left nothing for cannot be settled now, and must not
        // keep the card open over the others. Where all do, the gesture was passed over.
        let mut claims = self
            .gesture()
            .into_iter()
            .flat_map(|gesture| &gesture.claims);
        let waits: Vec<bool> = claims
            .by_ref()
            .map(|claim| self.not_left(claim).is_some())
            .collect();
        let every = waits.iter().all(|waits| *waits);
        let claims = self.progress().into_iter().zip(waits);
        let claims = claims.filter(|(_, waits)| every || !waits);
        match Verdict::all(claims.map(|(claim, _)| claim.verdict)) {
            Verdict::Fail { .. } => Standing::Failed,
            Verdict::Pending | Verdict::Undecided { .. } => Standing::Open,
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

    /// Whether the time of a gesture that runs alone is over, with the grace for its
    /// last answer.
    fn is_past_its_time(&self) -> bool {
        let running = &self.record[self.start..];
        let began = running.first().map_or(self.ms, |event| event.ms);
        self.gesture().is_some_and(|gesture| {
            gesture.alone && self.ms >= began + u64::from(gesture.seconds) * 1000 + ALONE_GRACE_MS
        })
    }

    /// Whether a gesture that runs alone has nothing to wait for: every claim
    /// passed or has the answers of all its checks, or its time is over. A claim
    /// with other checks may still change its mind before that.
    fn is_over_alone(&self) -> bool {
        let Some(gesture) = self.gesture().filter(|gesture| gesture.alone) else {
            return false;
        };
        let running = &self.record[self.start..];
        let answered = |check: &Check| {
            let Check::Auto { name } = check else {
                return false;
            };
            running
                .iter()
                .any(|e| matches!(&e.event, Event::Auto { name: ran, .. } if ran == name))
        };
        self.is_past_its_time()
            || gesture
                .claims
                .iter()
                .zip(self.progress())
                .all(|(claim, now)| {
                    now.verdict == Verdict::Pass
                        || claim.only_if.iter().chain(&claim.checks).all(answered)
                })
    }

    /// Closes a settled gesture once nothing happened for its quiet time, and
    /// one that runs alone also when it did not pass.
    pub fn tick(&mut self, ms: u64) -> bool {
        self.clock(ms);
        let quiet = self.gesture().map_or(0, Gesture::quiet);
        let over = self.standing() == Standing::Settled || self.is_over_alone();
        if !over || self.ms < self.touched + quiet {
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
        match self.gesture().map(|gesture| gesture.seconds) {
            Some(planned) if impossible.is_none() => self.pace.done(planned, self.ms),
            _ => self.pace.leave(),
        }
        self.go_on();
        self.begin();
        if self.gesture().is_none() {
            self.note_the_rest();
        }
    }

    /// Ends the session here: the running gesture as it stands, and every one
    /// behind it as not reached.
    pub fn end(&mut self) {
        if self.gesture().is_none() {
            return;
        }
        self.settle((Status::NotObserved, ""));
        self.end_ahead();
    }

    /// Ends the session before the hand began the running gesture, so that one
    /// was not reached either unless an earlier attempt has results.
    pub fn end_ahead(&mut self) {
        if self.gesture().is_none() {
            return;
        }
        self.after = None;
        self.index = self.catalog.gestures.len();
        self.attempt = 1;
        self.begin();
        self.note_the_rest();
    }

    /// Without a result nobody would see that an item is still open.
    fn note_the_rest(&mut self) {
        let rest = not_reached(&self.catalog, &self.results, self.ms);
        self.results.extend(rest);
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
        self.begin_keeping(Event::is_input);
    }

    /// The app could not do its part of this attempt. Nothing passes any
    /// more; a claim that failed in the owner's turn (`turn`) before this
    /// stays failed.
    pub fn void(&mut self, turn: bool) {
        self.told.take();
        self.void = Some(if turn { self.record.len() } else { self.start });
    }

    /// `open` is what becomes of a claim the record shows neither way.
    fn settle(&mut self, open: (Status, &str)) {
        let progress = self.progress();
        self.keep(&progress, open.0 != Status::NotPossible);
        let Some(gesture) = self.gesture() else {
            return;
        };
        // Silence after the app did all of it is a failure, unless it could not.
        let silent =
            open == (Status::NotObserved, "") && self.void.is_none() && self.is_past_its_time();
        let owed: Vec<Option<String>> = {
            let seen = self.seen(gesture);
            let owed = |claim: &Claim| silent.then(|| claim.owed(&seen)).flatten();
            gesture.claims.iter().map(owed).collect()
        };
        let events = &self.record[self.start..];
        let range = (
            events.first().map_or(0, |event| event.seq),
            events.last().map_or(0, |event| event.seq),
        );
        let mut passed = Vec::new();
        let mut results = Vec::new();
        let claims = gesture.claims.iter().zip(progress);
        for ((claim, progress), owed) in claims.zip(owed) {
            let (status, why, at) = match progress.verdict {
                Verdict::Pass => (Status::Pass, String::new(), Vec::new()),
                Verdict::Fail { why, at } => (Status::Fail, why, at),
                Verdict::Pending => match owed {
                    Some(why) => (Status::Fail, why, Vec::new()),
                    None => (open.0, open.1.to_owned(), Vec::new()),
                },
                // The owner's reason says more than the missing condition.
                Verdict::Undecided { why, at } if open.1.is_empty() => (open.0, why, at),
                Verdict::Undecided { .. } => (open.0, open.1.to_owned(), Vec::new()),
            };
            let result = ClaimResult {
                items: claim.items.clone(),
                gesture: gesture.id.clone(),
                instead_of: claim.instead_of.clone(),
                attempt: self.attempt,
                say: claim.say.clone(),
                source: claim.source,
                status,
                why,
                at,
                events: range,
                ms: self.ms,
                notes: progress.notes,
            };
            if status == Status::Pass && claim.checks.iter().any(Check::reads_input) {
                passed.push(result.clone());
            }
            results.push(result);
        }
        let texts = texts_of(events);
        self.results.extend(results);
        self.closed = Some(Closed { passed, texts });
    }

    fn begin(&mut self) {
        self.begin_keeping(|_| false);
    }

    /// `keep` says which events of the attempt so far stay known besides the
    /// facts.
    fn begin_keeping(&mut self, keep: fn(&Event) -> bool) {
        self.cued.clear();
        self.told.take();
        self.arranging = None;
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
        if self.gesture().is_some() {
            self.pace.arrive(self.ms);
        }
        let gesture = self.catalog.gestures.get(self.index);
        self.said = gesture.and_then(|gesture| gesture.in_attempt(self.attempt));
        if let Some(gesture) = gesture {
            let event = Event::Gesture {
                id: gesture.id.clone(),
                attempt: self.attempt,
            };
            self.push(event, self.ms);
        }
    }
}
