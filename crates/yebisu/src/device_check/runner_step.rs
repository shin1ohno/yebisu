//! One session in progress: the gesture on the card, what the app still has
//! to arrange for it, and the record. [`super::runner`] calls it from the
//! 33 ms poll and from the card's buttons.
use super::{
    acts,
    store::{self, Store},
};
use crate::{Error, Result, app::Smoke, settings::Values};
use gpui::Context;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    time::{Duration, Instant, SystemTime},
};
use yebisu_check::{
    catalog::{Act, Catalog, Gesture},
    event::{Event, Rect, Stamped},
    result::Build,
    session::{Session, Standing},
};

/// How long a practice host may take to appear.
const OPEN_LIMIT: Duration = Duration::from_secs(20);
/// After the app arranged a gesture, nothing may move for this long before
/// the owner's turn, so what the arranging caused is not taken for the hand.
const SETTLE: Duration = Duration::from_millis(400);
/// A screen that never rests (a program that prints) does not hold the
/// gesture back longer than this.
const SETTLE_LIMIT: Duration = Duration::from_secs(3);

/// Judging reads the gesture's whole record. A longer one is judged less
/// often, one poll later for each of these, so its cost stays the same.
const JUDGED_AT_ONCE: usize = 1000;

/// What does the acts of a practice host. `false` means the act is the
/// app's own ([`acts::perform`]).
pub(crate) trait Hosts {
    fn act(&self, act: &Act) -> Result<bool>;
}

/// Milliseconds since the session began, across a relaunch.
pub(super) struct Clock {
    pub(super) origin: Instant,
    pub(super) base: u64,
}

impl Clock {
    pub(super) fn ms(&self, at: Instant) -> u64 {
        let since = at.saturating_duration_since(self.origin).as_millis();
        self.base + u64::try_from(since).unwrap_or(u64::MAX - self.base)
    }
}

/// Whose turn it is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Phase {
    /// The owner connects or changes what the stage needs.
    Setup,
    /// The app opens hosts and sets options.
    Preparing,
    /// The owner's hands.
    Doing,
    /// The app could not arrange the gesture, so it proves nothing.
    Broken(String),
}

/// What a session needs besides its state.
pub(super) struct Kit {
    pub(super) hosts: Box<dyn Hosts>,
    pub(super) build: Build,
    /// The session's directory name.
    pub(super) name: String,
    pub(super) clock: Clock,
}

pub(super) struct Run {
    pub(super) session: Session,
    pub(super) phase: Phase,
    kit: Kit,
    /// The last event the log has.
    written: u64,
    /// The stage whose setup page was shown.
    stage: String,
    acts: VecDeque<Act>,
    /// The gesture's own checks. They run in the owner's turn: a result from
    /// before it would be no evidence.
    autos: Vec<Act>,
    /// The options this gesture set, and those of the gesture before it that
    /// have to go back.
    touched: BTreeSet<String>,
    revert: BTreeSet<String>,
    /// The practice hosts opened so far.
    pub(super) opened: Vec<String>,
    /// The one being opened, and since when.
    opening: Option<(String, Instant)>,
    /// When the last act of the arranging was done, and when something last
    /// moved.
    arranged: Option<Instant>,
    stirred: Instant,
    /// When the gesture began, on the clock of the diagnostics log.
    pub(super) since: SystemTime,
    /// The answers of this attempt. An answer stays: the card says afterwards
    /// what it means, so a second one would not be the owner's eye.
    pub(super) answers: BTreeMap<String, String>,
    /// Where marked text was last drawn, while it is open.
    pub(super) composing: Option<Rect>,
    /// The claims' standing when they were last judged.
    standing: Standing,
    /// Events of the gesture so far, and polls with new ones that were not
    /// judged yet.
    events: usize,
    unjudged: usize,
    /// When the last event was recorded, on the session's clock.
    last_ms: u64,
    /// Grows when the card has something new to say.
    revision: u64,
}

impl Run {
    /// A session whose running gesture begins now, or begins again.
    pub(super) fn new(session: Session, written: u64, kit: Kit, store: &mut Store) -> Self {
        let now = kit.clock.origin;
        let mut run = Self {
            session,
            phase: Phase::Setup,
            kit,
            written,
            stage: String::new(),
            acts: VecDeque::new(),
            autos: Vec::new(),
            touched: BTreeSet::new(),
            revert: BTreeSet::new(),
            opened: Vec::new(),
            opening: None,
            arranged: None,
            stirred: now,
            since: SystemTime::now(),
            answers: BTreeMap::new(),
            composing: None,
            standing: Standing::Open,
            events: 0,
            unjudged: 1,
            last_ms: 0,
            revision: 0,
        };
        // The log gets the beginning of the first gesture before anything else.
        run.write_new(store);
        run.launched(store, now);
        run.arrive(store, now);
        run
    }

    /// The same gesture goes on after the app was started again, because it
    /// asks for that: what the hand did before counts.
    pub(super) fn relaunched(session: Session, written: u64, kit: Kit, store: &mut Store) -> Self {
        let now = kit.clock.origin;
        let ms = kit.clock.ms(now);
        let mut run = Self::new_running(session, written, kit);
        // A cue whose reason lies before the relaunch was already followed.
        drop(run.session.due(ms));
        // The practice hosts are new; they take their part again. The app's
        // own part, such as the open host, is what the gesture looks at.
        let prepare = run.gesture().map(|gesture| gesture.prepare.clone());
        for act in prepare.unwrap_or_default() {
            if let Err(error) = run.kit.hosts.act(&act) {
                run.fail(store, &act, &error, now);
            }
        }
        run.launched(store, now);
        run
    }

    fn new_running(session: Session, written: u64, kit: Kit) -> Self {
        let now = kit.clock.origin;
        let stage = session.gesture().map(|gesture| gesture.stage.clone());
        Self {
            answers: answers(&session),
            opened: opened_hosts(session.catalog(), session.position().0),
            // They are still set: the settings file outlived the process.
            touched: session.gesture().map(set_options).unwrap_or_default(),
            autos: Vec::new(),
            revert: BTreeSet::new(),
            session,
            phase: Phase::Doing,
            kit,
            written,
            stage: stage.unwrap_or_default(),
            acts: VecDeque::new(),
            opening: None,
            arranged: None,
            stirred: now,
            since: SystemTime::now(),
            composing: None,
            standing: Standing::Open,
            events: 0,
            unjudged: 1,
            last_ms: 0,
            revision: 0,
        }
    }

    pub(super) fn gesture(&self) -> Option<&Gesture> {
        self.session.gesture()
    }

    /// What a button of the current card is for.
    pub(super) fn drawn(&self) -> Option<(String, u32)> {
        let gesture = self.gesture()?;
        Some((gesture.id.clone(), self.session.attempt()))
    }

    fn launched(&mut self, store: &mut Store, now: Instant) {
        let pid = std::process::id();
        self.record(store, Event::Launch { pid }, now);
    }

    /// Records an event of the app, the hand or a practice host.
    pub(super) fn record(&mut self, store: &mut Store, event: Event, at: Instant) {
        self.note(&event, at);
        let stamped = self.session.push(event, self.kit.clock.ms(at));
        self.recorded(store, stamped);
    }

    fn recorded(&mut self, store: &mut Store, stamped: Stamped) {
        self.written = stamped.seq;
        self.last_ms = stamped.ms;
        self.events += 1;
        self.unjudged = self.unjudged.max(1);
        store.event(stamped);
    }

    fn note(&mut self, event: &Event, at: Instant) {
        match event {
            Event::Candidate { offered, .. } => self.composing = Some(*offered),
            Event::Commit { .. } | Event::Discard { .. } => self.composing = None,
            Event::Mark { text, .. } if text.is_empty() => self.composing = None,
            _ => {}
        }
        if !matches!(
            event,
            Event::Candidate { .. } | Event::Stall { .. } | Event::Touch { .. }
        ) {
            self.stirred = self.stirred.max(at);
        }
    }

    /// One poll, after the tape's events were recorded. Whether the gesture
    /// changed.
    pub(super) fn poll(
        &mut self,
        app: &mut Smoke,
        store: &mut Store,
        owner: Option<&Values>,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> bool {
        // `owner` holds the owner's settings once they are safe on the disk;
        // nothing was set before that.
        let owner_safe = owner.is_some();
        if let Some(owner) = owner.filter(|_| !self.revert.is_empty()) {
            let options = std::mem::take(&mut self.revert);
            if let Err(error) = acts::revert(app, &options, owner, cx) {
                tracing::warn!(%error, "device session options not reverted");
            }
        }
        match self.phase {
            Phase::Setup | Phase::Broken(_) => false,
            Phase::Preparing => match self.arrange(app, store, owner_safe, now, cx) {
                Some(true) if self.at_rest(now) => {
                    self.start(store, now);
                    true
                }
                Some(_) => false,
                None => true,
            },
            Phase::Doing => {
                let ms = self.kit.clock.ms(now);
                if self.unjudged > 0 || ms <= self.last_ms.saturating_add(self.slowest_cue()) {
                    self.acts.extend(self.session.due(ms));
                }
                let arranged = self.arrange(app, store, owner_safe, now, cx);
                if arranged.is_none() {
                    return true;
                }
                self.judge_in_turn();
                if arranged != Some(true)
                    || self.standing != Standing::Settled
                    || !self.session.tick(ms)
                {
                    return false;
                }
                self.arrive(store, now);
                true
            }
        }
    }

    /// The longest a cue of the gesture waits after its reason.
    fn slowest_cue(&self) -> u64 {
        let cues = self.gesture().map(|gesture| gesture.cues.iter());
        cues.into_iter()
            .flatten()
            .map(|cue| cue.after_ms + 1)
            .max()
            .unwrap_or(0)
    }

    /// Judges the claims when something new was recorded.
    fn judge_in_turn(&mut self) {
        if self.unjudged == 0 {
            return;
        }
        if self.unjudged <= self.events / JUDGED_AT_ONCE {
            self.unjudged += 1;
            return;
        }
        self.judge();
    }

    fn judge(&mut self) {
        self.unjudged = 0;
        self.standing = self.session.standing();
        self.revision += 1;
    }

    fn at_rest(&mut self, now: Instant) -> bool {
        let arranged = *self.arranged.get_or_insert(now);
        now.saturating_duration_since(self.stirred.max(arranged)) >= SETTLE
            || now.saturating_duration_since(arranged) >= SETTLE_LIMIT
    }

    /// Does the acts in order, each after the one before it took effect.
    /// `Some(true)` when none is left, `None` when one failed.
    fn arrange(
        &mut self,
        app: &mut Smoke,
        store: &mut Store,
        owner_safe: bool,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Option<bool> {
        loop {
            if let Some((host, since)) = &self.opening {
                if acts::shown(app, host) {
                    self.opening = None;
                    self.stirred = self.stirred.max(now);
                } else if now.saturating_duration_since(*since) < OPEN_LIMIT {
                    return Some(false);
                } else {
                    let act = Act::Open { host: host.clone() };
                    let error = Error::DeviceCheck("the practice host did not open".into());
                    self.fail(store, &act, &error, now);
                    return None;
                }
            }
            // The owner's settings are on the disk before the first change.
            if matches!(self.acts.front(), Some(Act::Set { .. })) && !owner_safe {
                return Some(false);
            }
            let Some(act) = self.acts.pop_front() else {
                return Some(true);
            };
            let done = match self.kit.hosts.act(&act) {
                Ok(true) => Ok(()),
                Ok(false) => acts::perform(app, &act, self.since, cx).map(|()| match &act {
                    Act::Open { host } => {
                        self.opening = Some((host.clone(), now));
                        if !self.opened.contains(host) {
                            self.opened.push(host.clone());
                        }
                    }
                    Act::Set { option, .. } => {
                        self.touched.insert(option.clone());
                    }
                    _ => {}
                }),
                Err(error) => Err(error),
            };
            if let Err(error) = done {
                self.fail(store, &act, &error, now);
                return None;
            }
        }
    }

    /// A gesture the app could not arrange must not look like a failure of
    /// the hand, or like a pass.
    fn fail(&mut self, store: &mut Store, act: &Act, error: &Error, now: Instant) {
        let name = acts::name(act);
        let event = Event::Auto {
            name: format!("act {name}"),
            ok: false,
            detail: error.to_string(),
        };
        self.record(store, event, now);
        self.acts.clear();
        self.opening = None;
        self.phase = Phase::Broken(format!("{name}: {error}"));
        self.revision += 1;
    }

    /// The owner's turn begins: only what happens from here on is evidence.
    fn start(&mut self, store: &mut Store, now: Instant) {
        self.session.rebegin();
        self.phase = Phase::Doing;
        self.since = SystemTime::now();
        self.stirred = now;
        self.answers.clear();
        self.acts.extend(std::mem::take(&mut self.autos));
        self.events = 0;
        self.judge();
        self.save(store);
    }

    /// The session put another gesture (or the same one again) up.
    fn arrive(&mut self, store: &mut Store, now: Instant) {
        self.answers.clear();
        self.acts.clear();
        self.opening = None;
        self.revert.append(&mut self.touched);
        self.since = SystemTime::now();
        let new_stage = match self.session.gesture() {
            None => {
                self.revision += 1;
                return self.finish(store);
            }
            Some(gesture) => gesture.stage != self.stage,
        };
        if new_stage {
            self.phase = Phase::Setup;
            self.stage = self.gesture().map(|g| g.stage.clone()).unwrap_or_default();
        } else {
            self.prepare(now);
        }
        self.events = 0;
        self.judge();
        self.save(store);
    }

    fn prepare(&mut self, now: Instant) {
        let prepare = self.gesture().map(|gesture| gesture.prepare.clone());
        let (autos, acts): (Vec<Act>, Vec<Act>) = prepare
            .unwrap_or_default()
            .into_iter()
            .partition(|act| matches!(act, Act::Auto { .. }));
        self.arranged = None;
        self.stirred = now;
        self.phase = if acts.is_empty() && self.revert.is_empty() {
            self.acts = autos.into();
            Phase::Doing
        } else {
            self.autos = autos;
            self.acts = acts.into();
            Phase::Preparing
        };
    }

    /// The setup page was confirmed.
    pub(super) fn ready(&mut self, store: &mut Store, now: Instant) {
        if self.phase != Phase::Setup {
            return;
        }
        self.prepare(now);
        if self.phase == Phase::Doing {
            // Whatever happened while the owner connected things is over.
            self.start(store, now);
        }
        self.revision += 1;
    }

    /// Outside the owner's turn nothing is evidence, so an attempt that ends
    /// there passes no claim. A failure seen before the arranging broke stays.
    fn drop_unproven(&mut self) {
        let failed =
            matches!(self.phase, Phase::Broken(_)) && self.session.standing() == Standing::Failed;
        if self.phase != Phase::Doing && !failed {
            self.session.rebegin();
        }
    }

    pub(super) fn again(&mut self, store: &mut Store, now: Instant) {
        self.drop_unproven();
        self.write_new(store);
        self.session.again();
        self.arrive(store, now);
    }

    /// Ends the gesture as it stands, or as impossible for `reason`.
    pub(super) fn close(&mut self, store: &mut Store, reason: Option<&str>, now: Instant) {
        self.drop_unproven();
        self.write_new(store);
        self.session.close(reason);
        self.arrive(store, now);
    }

    /// Ends every gesture of the stage as impossible.
    pub(super) fn skip_stage(&mut self, store: &mut Store, reason: &str, now: Instant) {
        let stage = self.stage.clone();
        self.drop_unproven();
        self.write_new(store);
        while self.gesture().is_some_and(|gesture| gesture.stage == stage) {
            self.session.close(Some(reason));
            self.write_new(store);
        }
        self.arrive(store, now);
    }

    /// The first answer of an attempt counts.
    pub(super) fn answer(
        &mut self,
        store: &mut Store,
        question: &str,
        choice: &str,
        now: Instant,
    ) -> Result<()> {
        if self.phase != Phase::Doing || self.answers.contains_key(question) {
            return Ok(());
        }
        let ms = self.kit.clock.ms(now);
        let stamped = self.session.answer(question, choice, ms)?;
        self.recorded(store, stamped);
        self.answers.insert(question.to_owned(), choice.to_owned());
        self.judge();
        Ok(())
    }

    /// The claims' standing as the card shows it.
    pub(super) fn standing(&self) -> &Standing {
        &self.standing
    }

    pub(super) fn revision(&self) -> u64 {
        self.revision
    }

    /// The state and the results so far, for a relaunch.
    pub(super) fn save(&mut self, store: &mut Store) {
        self.write_new(store);
        if let Some(saved) = self.session.saved() {
            store.state(saved);
        }
        store.results(self.results(false));
    }

    /// The session itself records the beginning of a gesture; the log gets it
    /// here.
    fn write_new(&mut self, store: &mut Store) {
        let Some(saved) = self.session.saved() else {
            return;
        };
        for event in saved.record {
            if event.seq > self.written {
                self.written = event.seq;
                store.event(event);
            }
        }
    }

    fn finish(&mut self, store: &mut Store) {
        store.finish(self.results(true));
    }

    fn results(&self, finished: bool) -> serde_json::Value {
        store::results(
            &self.kit.build,
            &self.kit.name,
            &self.session.catalog().id,
            finished,
            self.phase == Phase::Doing,
            self.session.results(),
        )
    }
}

fn answers(session: &Session) -> BTreeMap<String, String> {
    let Some(saved) = session.saved() else {
        return BTreeMap::new();
    };
    saved
        .record
        .into_iter()
        .skip(saved.start)
        .filter_map(|event| match event.event {
            Event::Answer { question, choice } => Some((question, choice)),
            _ => None,
        })
        .collect()
}

fn set_options(gesture: &Gesture) -> BTreeSet<String> {
    let cued = gesture.cues.iter().map(|cue| &cue.act);
    gesture
        .prepare
        .iter()
        .chain(cued)
        .filter_map(|act| match act {
            Act::Set { option, .. } => Some(option.clone()),
            _ => None,
        })
        .collect()
}

/// Whether the gesture asks the owner to start the app again, so that the
/// session goes on by itself afterwards.
pub(super) fn expects_relaunch(gesture: &Gesture) -> bool {
    fn asks(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::Object(fields) => {
                fields.get("is").and_then(|is| is.as_str()) == Some("relaunched")
                    || fields.values().any(asks)
            }
            serde_json::Value::Array(values) => values.iter().any(asks),
            _ => false,
        }
    }
    serde_json::to_value(gesture).is_ok_and(|gesture| asks(&gesture))
}

/// The practice hosts the session opened up to its running gesture; a
/// relaunched app needs them in the host list before it restores what was
/// open.
fn opened_hosts(catalog: &Catalog, index: usize) -> Vec<String> {
    let mut hosts: Vec<String> = catalog
        .gestures
        .iter()
        .take(index + 1)
        .flat_map(|gesture| {
            let cued = gesture.cues.iter().map(|cue| &cue.act);
            gesture.prepare.iter().chain(cued)
        })
        .filter_map(|act| match act {
            Act::Open { host } => Some(host.clone()),
            _ => None,
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}
