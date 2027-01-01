//! One session in progress: the gesture on the card, what the app still has
//! to arrange for it, and the record. [`super::runner`] calls it from the
//! 33 ms poll and from the card's buttons.
use super::{
    acts::{self, Copying, Turn},
    acts_run, auto, recorder,
    store::{self, At, Store},
};
use crate::{Error, Result, app::Smoke, settings::Values};
use gpui::Context;
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    path::PathBuf,
    sync::{Arc, mpsc::TryRecvError},
    time::{Duration, Instant, SystemTime},
};
use yebisu_check::{
    catalog::{Act, Catalog, Gesture},
    event::{Event, Rect, Stamped},
    result::Build,
    session::{Session, Standing},
};

/// How long an act may take to show its effect, such as a practice host to
/// appear.
const WAIT_LIMIT: Duration = Duration::from_secs(20);
/// After the app arranged a gesture, nothing may move for this long before
/// the owner's turn, so what the arranging caused is not taken for the hand.
const SETTLE: Duration = Duration::from_millis(400);
/// A screen that never rests (a program that prints) does not hold the
/// gesture back longer than this.
const SETTLE_LIMIT: Duration = Duration::from_secs(3);

/// Why an attempt failed in which nobody asked the app to end.
const ENDED: &str = "the app ended while it was on the screen";

/// Judging reads the gesture's whole record. A longer one is judged less
/// often, one poll later for each of these, so its cost stays the same.
const JUDGED_AT_ONCE: usize = 1000;
/// Time alone can settle a claim: what did not arrive by now is lost. So open
/// ones are judged again this often although nothing new was recorded.
const JUDGED_AGAIN: u64 = 1000;

/// The marker lines that the claims, questions and cues of a gesture name.
pub(super) fn marks(gesture: &Gesture) -> Vec<String> {
    fn gather(value: &serde_json::Value, found: &mut BTreeSet<String>) {
        match value {
            serde_json::Value::Object(parts) => {
                found.extend(
                    parts
                        .get("mark")
                        .and_then(|mark| mark.as_str().map(str::to_owned)),
                );
                // A check of the app alone names them inside its own name.
                let named = parts.get("name").and_then(serde_json::Value::as_str);
                found.extend(named.map(yebisu_check::review::marks).unwrap_or_default());
                let listed = parts.get("marks").and_then(serde_json::Value::as_array);
                let listed = listed.into_iter().flatten();
                found.extend(listed.filter_map(|mark| mark.as_str().map(str::to_owned)));
                parts.values().for_each(|part| gather(part, found));
            }
            serde_json::Value::Array(parts) => {
                parts.iter().for_each(|part| gather(part, found));
            }
            _ => {}
        }
    }
    let mut found = BTreeSet::new();
    gather(&serde_json::json!(gesture), &mut found);
    found.into_iter().filter(|mark| !mark.is_empty()).collect()
}

/// What does the acts of a practice host. `false` means the act is the
/// app's own ([`acts::perform`]).
pub(crate) trait Hosts {
    fn act(&self, act: &Act) -> Result<bool>;
    /// They were started for this session just now. On a Mac they outlive a
    /// closed window, with everything that was typed into them.
    fn fresh(&self) -> bool {
        true
    }
}

/// Milliseconds since the session began, across a relaunch.
pub(super) struct Clock {
    pub(super) origin: Instant,
    pub(super) base: u64,
}

/// How the process before this one ended in the running gesture.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum End {
    /// Nothing of the attempt is left to keep.
    Apart,
    /// The owner closed the app after the attempt had failed.
    Failed,
    /// The app ended by itself in the middle of the owner's turn.
    Crashed,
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
    /// The session's directory, which is named by its start.
    pub(super) dir: PathBuf,
    /// The catalog, for the checks that read the session back.
    pub(super) catalog: Arc<Catalog>,
    pub(super) clock: Clock,
    /// This process, so that a window opened again in it is no relaunch.
    pub(super) pid: u32,
}

/// What an act still has to show before the next one is done.
enum Wait {
    /// The practice host is on the screen.
    Host(String),
    /// The owner's settings are on the disk, before the first change.
    Settings,
    /// The picture is on the pasteboard, until when a paste would take what the
    /// owner copied elsewhere; or the app's own command ran.
    Done(Copying),
    /// The app shows what was arranged, so its commands find it.
    Arranged(Act),
}

impl Wait {
    /// `Ok(false)` while it is not there yet.
    fn over(&self, app: &Smoke, owner_safe: bool) -> Result<bool> {
        match self {
            Self::Host(host) => Ok(acts::shown(app, host)),
            Self::Settings => Ok(owner_safe),
            Self::Arranged(act) => Ok(acts::arranged(app, act)),
            Self::Done(done) => match done.try_recv() {
                Ok(result) => result.map(|()| true),
                Err(TryRecvError::Empty) => Ok(false),
                Err(TryRecvError::Disconnected) => self.late(),
            },
        }
    }

    fn late(&self) -> Result<bool> {
        let why = match self {
            Self::Host(_) => "the practice host did not open",
            Self::Settings => "the owner's settings are not on the disk",
            Self::Done(_) => "the app did not do it in time",
            Self::Arranged(_) => "the app does not show what was arranged",
        };
        Err(Error::DeviceCheck(why.into()))
    }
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
    /// The gesture before this one had yebisu run commands, which may have left
    /// a sheet open.
    untidy: bool,
    ran: bool,
    /// What practice hosts were told in this attempt. They do it later, and say
    /// so when they could not.
    told: Vec<Act>,
    undone: Option<(Act, String)>,
    /// The practice hosts opened so far.
    pub(super) opened: Vec<String>,
    /// The act whose effect is not there yet, and since when.
    waiting: Option<(Act, Wait, Instant)>,
    /// When the last act of the arranging was done, and when something last
    /// moved.
    arranged: Option<Instant>,
    stirred: Instant,
    /// When the gesture began, on the clock of the diagnostics log.
    since: SystemTime,
    /// Lives as long as the attempt: see [`Turn`].
    alive: Arc<()>,
    /// Where the attempt stands in the files, once a check asks.
    place: Option<Arc<auto::Place>>,
    /// The conditions of the attempt are still to be written down.
    unheaded: bool,
    /// The answers of this attempt. An answer stays: the card says afterwards
    /// what it means, so a second one would not be the owner's eye.
    pub(super) answers: BTreeMap<String, String>,
    /// Where marked text was last drawn, while it is open.
    pub(super) composing: Option<Rect>,
    /// The claims' standing when they were last judged, and when that was on
    /// the session's clock.
    standing: Standing,
    judged: u64,
    /// Events of the gesture so far, and polls with new ones that were not
    /// judged yet.
    events: usize,
    unjudged: usize,
    /// When the last event was recorded, and when the cues were last asked
    /// for, on the session's clock.
    last_ms: u64,
    asked: u64,
    /// The app has left the screen, so an end of the process is the owner's;
    /// with it, whether the attempt had failed by then. What leaving does, such
    /// as ending a composition, is no failure of the attempt.
    left: Option<bool>,
    /// The owner stopped here: a relaunch is not the gesture's.
    paused: bool,
    /// Grows when the card has something new to say.
    revision: u64,
}

impl Run {
    /// A session whose running gesture begins now, or begins again after `end`.
    pub(super) fn new(
        session: Session,
        written: u64,
        kit: Kit,
        end: End,
        store: &mut Store,
    ) -> Self {
        let now = kit.clock.origin;
        let mut run = Self {
            // A session from the start page begins with a stage's page.
            stage: String::new(),
            phase: Phase::Setup,
            answers: BTreeMap::new(),
            opened: Vec::new(),
            touched: BTreeSet::new(),
            ..Self::going_on(session, written, kit)
        };
        // The log gets the beginning of the first gesture before anything else.
        run.write_new(store);
        match end {
            End::Apart => {}
            End::Failed => run.keep_failure(store),
            End::Crashed => {
                // The attempt stays in the results as a failure, and the next
                // one counts.
                let event = Event::Auto {
                    name: "stayed open".into(),
                    ok: false,
                    detail: ENDED.into(),
                    open: false,
                };
                run.record(store, event, now);
                run.session.again_after(ENDED);
                run.write_new(store);
            }
        }
        run.launched(store, now);
        run.arrive(store, now);
        run
    }

    /// The same gesture goes on after the app was started again, because it
    /// asks for that: what the hand did before counts.
    pub(super) fn relaunched(session: Session, written: u64, kit: Kit, store: &mut Store) -> Self {
        let now = kit.clock.origin;
        let ms = kit.clock.ms(now);
        let mut run = Self::going_on(session, written, kit);
        // A cue whose reason lies before the relaunch was already followed.
        drop(run.session.due(ms));
        // New practice hosts take their part again. The app's own part, such as
        // the open host, is what the gesture looks at.
        let fresh = run.kit.hosts.fresh();
        let prepare = run.gesture().map(|gesture| gesture.prepare.clone());
        for act in prepare.unwrap_or_default() {
            if fresh {
                match run.kit.hosts.act(&act) {
                    Ok(true) => run.told.push(act.clone()),
                    Ok(false) => {}
                    Err(error) => run.fail(store, &act, &error, now),
                }
            }
            // The recorder is new as well.
            if let Act::CopyText { text } = &act {
                recorder::shows(text);
            }
        }
        run.tell_prompt();
        run.launched(store, now);
        // The app is on the screen again; an end from here on is a new one.
        run.save(store);
        run
    }

    fn going_on(session: Session, written: u64, kit: Kit) -> Self {
        let now = kit.clock.origin;
        let stage = session.gesture().map(|gesture| gesture.stage.clone());
        Self {
            answers: answers(&session),
            opened: opened_hosts(session.catalog(), session.position().0),
            // They are still set: the settings file outlived the process.
            touched: session.gesture().map(set_options).unwrap_or_default(),
            autos: Vec::new(),
            revert: BTreeSet::new(),
            untidy: false,
            ran: false,
            told: Vec::new(),
            undone: None,
            session,
            phase: Phase::Doing,
            kit,
            written,
            stage: stage.unwrap_or_default(),
            acts: VecDeque::new(),
            waiting: None,
            arranged: None,
            stirred: now,
            since: SystemTime::now(),
            alive: Arc::new(()),
            place: None,
            unheaded: false,
            composing: None,
            standing: Standing::Open,
            judged: 0,
            events: 0,
            unjudged: 1,
            last_ms: 0,
            asked: 0,
            left: None,
            paused: false,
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

    /// Records the start of this process once: after a pause, or in a window
    /// that was closed and opened again, it is not a new one.
    fn launched(&mut self, store: &mut Store, now: Instant) {
        let pid = self.kit.pid;
        let known = self.session.saved().is_some_and(|saved| {
            let mut launches = saved.record.iter().rev();
            launches.find_map(|event| match event.event {
                Event::Launch { pid } => Some(pid),
                _ => None,
            }) == Some(pid)
        });
        if !known {
            self.record(store, Event::Launch { pid }, now);
        }
    }

    /// What a check or a copy that runs on its own keeps of this attempt.
    fn turn(&mut self) -> Turn {
        if self.place.is_none()
            && let Some(gesture) = self.session.gesture()
        {
            let results = self.session.results().len();
            let (dir, catalog) = (self.kit.dir.clone(), self.kit.catalog.clone());
            let place = auto::Place::new(dir, catalog, gesture, self.written, results);
            self.place = Some(Arc::new(place));
        }
        Turn::new(self.since, &self.alive).at(self.place.clone())
    }

    /// Whether the running gesture needs nobody.
    fn is_alone(&self) -> bool {
        self.gesture().is_some_and(|gesture| gesture.alone)
    }

    /// Whatever still runs for the attempt before brings nothing any more.
    fn new_turn(&mut self, now: Instant) {
        self.since = SystemTime::now();
        self.alive = Arc::new(());
        self.place = None;
        self.unheaded = true;
        self.last_ms = self.kit.clock.ms(now);
    }

    /// Records an event of the app, the hand or a practice host.
    pub(super) fn record(&mut self, store: &mut Store, event: Event, at: Instant) {
        self.note(&event, at);
        let results = self.session.results().len();
        let stamped = self.session.push(event, self.kit.clock.ms(at));
        self.recorded(store, stamped);
        if self.session.results().len() > results {
            // It failed the gesture before, which has to be known also when
            // the app ends in this one.
            self.save(store);
        }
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
            Event::Host { host, did, .. } => {
                if let Some(what) = did.strip_prefix("failed ") {
                    let mut told = self.told.iter().rev();
                    if let Some(act) = told.find(|act| what.starts_with(&acts::name(act))) {
                        self.undone = Some((act.clone(), format!("{host} {did}")));
                    }
                }
            }
            _ => {}
        }
        if !matches!(
            event,
            Event::Candidate { .. } | Event::Log { .. } | Event::Stall { .. } | Event::Touch { .. }
        ) {
            self.stirred = self.stirred.max(at);
        }
    }

    /// One poll, after the tape's events were recorded.
    pub(super) fn poll(
        &mut self,
        app: &mut Smoke,
        store: &mut Store,
        owner: Option<&Values>,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) {
        // `owner` holds the owner's settings once they are safe on the disk;
        // nothing was set before that.
        let owner_safe = owner.is_some();
        if let Some(owner) = owner.filter(|_| !self.revert.is_empty()) {
            let options = std::mem::take(&mut self.revert);
            if let Err(error) = acts::revert(app, &options, owner, cx) {
                tracing::warn!(%error, "device session options not reverted");
            }
        }
        if std::mem::take(&mut self.untidy) {
            acts_run::tidy(cx);
        }
        if let Some((act, why)) = self.undone.take() {
            return self.fail(store, &act, &Error::DeviceCheck(why), now);
        }
        match self.phase {
            // Nobody stands by to press a button; the results say that it was
            // not observed.
            Phase::Broken(_) if self.is_alone() => self.close(store, None, now),
            Phase::Setup | Phase::Broken(_) => {}
            Phase::Preparing => {
                if self.arrange(app, store, owner_safe, now, cx) == Some(true) && self.at_rest(now)
                {
                    self.session.hand_over();
                    self.start(store, now);
                }
            }
            Phase::Doing => {
                if std::mem::take(&mut self.unheaded) {
                    let header = recorder::header(app, &self.kit.build);
                    self.record(store, Event::Header(Box::new(header)), now);
                }
                let ms = self.kit.clock.ms(now);
                let waits = self.standing == Standing::Open || self.is_alone();
                let again = waits && ms >= self.judged + JUDGED_AGAIN;
                // Until one look came after the last moment a cue can be due,
                // however late the poll is.
                if self.unjudged > 0
                    || again
                    || self.asked <= self.last_ms.saturating_add(self.slowest_cue())
                {
                    self.asked = ms;
                    self.acts.extend(self.session.due(ms));
                }
                let arranged = self.arrange(app, store, owner_safe, now, cx);
                if arranged.is_none() {
                    return;
                }
                if again {
                    self.judge();
                } else {
                    self.judge_in_turn();
                }
                let may_end = self.standing == Standing::Settled || again && self.is_alone();
                if arranged == Some(true) && may_end && self.session.tick(ms) {
                    self.arrive(store, now);
                }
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
        self.judged = self.session.ms();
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
            if let Some((act, wait, since)) = &self.waiting {
                let there = match wait.over(app, owner_safe) {
                    Ok(false) if now.saturating_duration_since(*since) >= WAIT_LIMIT => wait.late(),
                    there => there,
                };
                match there {
                    Ok(true) => {
                        if matches!((act, wait), (Act::CopyImage { .. }, Wait::Done(_))) {
                            recorder::put_on_the_pasteboard();
                        }
                        self.waiting = None;
                        self.stirred = self.stirred.max(now);
                    }
                    Ok(false) => return Some(false),
                    Err(error) => {
                        let act = act.clone();
                        self.fail(store, &act, &error, now);
                        return None;
                    }
                }
            }
            let Some(act) = self.acts.pop_front() else {
                return Some(true);
            };
            if option(&act).is_some() && !owner_safe {
                self.waiting = Some((act.clone(), Wait::Settings, now));
                self.acts.push_front(act);
                return Some(false);
            }
            let turn = self.turn();
            let done = match self.kit.hosts.act(&act) {
                Ok(true) => {
                    self.told.push(act.clone());
                    let wait = matches!(act, Act::Arrange { .. });
                    let wait = wait.then(|| Wait::Arranged(act.clone()));
                    self.waiting = wait.map(|wait| (act.clone(), wait, now));
                    Ok(())
                }
                Ok(false) => acts::perform(app, &act, &turn, cx).map(|copying| {
                    let wait = match &act {
                        Act::Open { host, .. } => {
                            if !self.opened.contains(host) {
                                self.opened.push(host.clone());
                            }
                            Some(Wait::Host(host.clone()))
                        }
                        Act::Run { .. } => {
                            self.ran = true;
                            copying.map(Wait::Done)
                        }
                        _ => copying.map(Wait::Done),
                    };
                    if matches!(act, Act::CopyText { .. }) {
                        recorder::put_on_the_pasteboard();
                    }
                    self.touched.extend(option(&act).map(str::to_owned));
                    self.waiting = wait.map(|wait| (act.clone(), wait, now));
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
    /// the hand, or like a pass: without the app's part, what was seen may be
    /// right for the wrong reason.
    fn fail(&mut self, store: &mut Store, act: &Act, error: &Error, now: Instant) {
        if !matches!(self.phase, Phase::Broken(_)) {
            self.session.void(self.phase == Phase::Doing);
        }
        let name = acts::name(act);
        let event = Event::Auto {
            name: format!("act {name}"),
            ok: false,
            detail: error.to_string(),
            open: false,
        };
        self.record(store, event, now);
        self.acts.clear();
        self.waiting = None;
        self.phase = Phase::Broken(format!("{}（{error}）", acts::undone(act)));
        self.judge();
        // The hand's turn is over: an end of the app is no failure of it.
        self.save(store);
    }

    /// The owner's turn begins: only what happens from here on is evidence.
    fn start(&mut self, store: &mut Store, now: Instant) {
        self.phase = Phase::Doing;
        self.new_turn(now);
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
        self.waiting = None;
        self.told.clear();
        self.undone = None;
        self.revert.append(&mut self.touched);
        self.untidy |= std::mem::take(&mut self.ran);
        self.new_turn(now);
        let new_stage = match self.session.gesture() {
            None => {
                self.revision += 1;
                return self.finish(store);
            }
            Some(gesture) => gesture.stage != self.stage,
        };
        if new_stage {
            self.stage = self.gesture().map(|g| g.stage.clone()).unwrap_or_default();
        }
        // A stage that asks for nothing begins by itself.
        let asks = |stage: &str| {
            let stage = self.session.catalog().stage(stage);
            stage.is_none_or(|stage| !stage.setup.is_empty())
        };
        if new_stage && asks(&self.stage) {
            self.phase = Phase::Setup;
        } else {
            self.prepare(now);
        }
        self.events = 0;
        self.judge();
        self.save(store);
    }

    /// What the card asks for may be recorded as it is, also where a saved
    /// host's address would go, and the marker lines the claims name are looked
    /// for on the terminal.
    fn tell_prompt(&self) {
        let Some(gesture) = self.gesture() else {
            return;
        };
        if let Some(text) = gesture.text.as_deref() {
            recorder::shows(text);
        }
        recorder::looks_for(marks(gesture));
    }

    fn prepare(&mut self, now: Instant) {
        self.tell_prompt();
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
        // Whatever happened while the owner connected things is over.
        self.session.rebegin();
        self.write_new(store);
        self.prepare(now);
        if self.phase == Phase::Doing {
            self.start(store, now);
        }
        self.revision += 1;
    }

    /// Outside the owner's turn nothing is evidence, so an attempt that ends
    /// there passes no claim and fails none. One that broke is void already.
    fn drop_unproven(&mut self) {
        if matches!(self.phase, Phase::Setup | Phase::Preparing) {
            self.session.rebegin();
        }
    }

    /// Judges what comes next by the time `now`. No poll may have brought it
    /// since the last event. Only for the end of an attempt, which needs no cue
    /// any more.
    fn catch_up(&mut self, now: Instant) {
        drop(self.session.due(self.kit.clock.ms(now)));
    }

    /// An attempt that is given up although it failed already stays in the
    /// results, as with [`Self::again`].
    fn keep_failure(&mut self, store: &mut Store) {
        if self.session.standing() == Standing::Failed {
            self.session.again();
            self.write_new(store);
        }
    }

    pub(super) fn again(&mut self, store: &mut Store, now: Instant) {
        self.catch_up(now);
        self.drop_unproven();
        self.write_new(store);
        self.session.again();
        self.arrive(store, now);
    }

    /// Ends the gesture as it stands, or as impossible for `reason`.
    pub(super) fn close(&mut self, store: &mut Store, reason: Option<&str>, now: Instant) {
        self.catch_up(now);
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

    pub(super) fn written(&self) -> u64 {
        self.written
    }

    /// The owner stops here for now.
    pub(super) fn pause(&mut self, store: &mut Store, now: Instant) {
        self.catch_up(now);
        self.drop_unproven();
        self.write_new(store);
        self.keep_failure(store);
        self.paused = true;
        self.save(store);
    }

    /// The app leaves the screen, or has left it already.
    pub(super) fn leave(&mut self) {
        let failed = self.phase == Phase::Doing && self.standing == Standing::Failed;
        self.left.get_or_insert(failed);
    }

    /// The app is on the screen; whether it had left it.
    pub(super) fn come_back(&mut self) -> bool {
        self.left.take().is_some()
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

    /// The results as if the owner stopped here: a running attempt that failed
    /// already is among them.
    fn results(&self, finished: bool) -> serde_json::Value {
        let hands = self.phase == Phase::Doing && !self.paused;
        let failed = hands
            && !finished
            && self.left.unwrap_or(true)
            && self.session.standing() == Standing::Failed;
        let stopped = failed
            .then(|| self.session.saved())
            .flatten()
            .and_then(|saved| Session::resume(self.session.catalog().clone(), saved).ok())
            .map(|mut stopped| {
                stopped.again();
                stopped.results().to_vec()
            });
        store::results(
            &self.kit.build,
            &self.kit.dir,
            self.session.catalog(),
            finished,
            At {
                hands,
                left: self.left.is_some(),
                failed,
            },
            stopped.as_deref().unwrap_or_else(|| self.session.results()),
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
        .filter_map(|act| option(act).map(str::to_owned))
        .collect()
}

/// The owner's setting that `act` changes.
fn option(act: &Act) -> Option<&str> {
    match act {
        Act::Set { option, .. } => Some(option),
        Act::Run { command, .. } => acts_run::sets(command),
        _ => None,
    }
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
            Act::Open { host, .. } => Some(host.clone()),
            _ => None,
        })
        .collect();
    hosts.sort();
    hosts.dedup();
    hosts
}
