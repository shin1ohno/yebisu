//! One session in progress: the gesture on the card, what the app still has
//! to arrange for it, and the record. [`super::runner`] calls it from the
//! 33 ms poll and from the card's buttons.
use super::{
    acts::{self, Copying, Turn},
    acts_run, auto, guard, recorder,
    runner_catalog::{marks, opened_hosts, option, parts, set_options, touched},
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
    checks::cells_of,
    event::{Cells, Event, Placement, Rect, Size, Spot, Stamped},
    result::Build,
    session::{Session, Standing},
};

#[path = "runner_arrange.rs"]
mod arrange;
#[path = "runner_end.rs"]
mod end;
use arrange::Wait;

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

/// The practice hosts of a session that ends on a page: nobody does anything there.
pub(super) struct Nobody;
impl Hosts for Nobody {
    fn act(&self, _: &Act) -> Result<bool> {
        Ok(true)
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

pub(super) struct Run {
    pub(super) session: Session,
    pub(super) phase: Phase,
    kit: Kit,
    /// The last event the log has, and the last one from before this run.
    written: u64,
    before: u64,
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
    /// The hand may have changed a setting, as the card said or not. The gesture finds
    /// the owner's all the same.
    strayed: bool,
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
    /// Where each part was painted last, by the recorder's names, and the parts
    /// that the running gesture is about.
    painted: BTreeMap<String, Rect>,
    about: BTreeSet<String>,
    /// The text that a practice host printed last, and the terminal's place with the
    /// size of its cells.
    printed: Option<Spot>,
    cells: Option<(Rect, Size)>,
    /// Where each part that a later drawing shows was painted last, also when it is
    /// gone by now.
    drawn_once: BTreeMap<String, Rect>,
    /// Where the attempt stands in the files, once a check asks.
    place: Option<Arc<auto::Place>>,
    /// The conditions of the attempt are still to be written down.
    unheaded: bool,
    /// Where marked text was last drawn, while it is open.
    pub(super) composing: Option<Rect>,
    /// Where a keyboard that is not docked lies over the app.
    pub(super) floating: Option<Rect>,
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
    /// `back` is one that failed and is done first.
    pub(super) fn new(
        session: Session,
        written: u64,
        kit: Kit,
        end: End,
        back: Option<&str>,
        store: &mut Store,
    ) -> Result<Self> {
        let now = kit.clock.origin;
        let mut run = Self {
            // A session from the start page begins with a stage's page.
            stage: String::new(),
            phase: Phase::Setup,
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
        if let Some(gesture) = back {
            run.session.go_back(gesture)?;
            run.write_new(store);
        }
        run.arrive(store, now);
        Ok(run)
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
            if let Act::CopyText { text } | Act::Fill { text, .. } = &act {
                recorder::shows(text);
            }
        }
        run.guard_anew();
        run.tell_prompt();
        if run.launched(store, now) {
            run.record(store, Event::Reopened, now);
        }
        // The app is on the screen again; an end from here on is a new one.
        run.save(store);
        run
    }

    fn going_on(session: Session, written: u64, kit: Kit) -> Self {
        let now = kit.clock.origin;
        let stage = session.gesture().map(|gesture| gesture.stage.clone());
        Self {
            opened: opened_hosts(session.catalog(), session.position().0),
            // They are still set: the settings file outlived the process.
            touched: session.gesture().map(set_options).unwrap_or_default(),
            autos: Vec::new(),
            revert: BTreeSet::new(),
            strayed: false,
            untidy: false,
            ran: false,
            told: Vec::new(),
            undone: None,
            session,
            phase: Phase::Doing,
            kit,
            written,
            before: written,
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
            floating: None,
            painted: BTreeMap::new(),
            about: BTreeSet::new(),
            printed: None,
            cells: None,
            drawn_once: BTreeMap::new(),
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
    /// that was closed and opened again, it is not a new one. Whether it was known.
    fn launched(&mut self, store: &mut Store, now: Instant) -> bool {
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
        known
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
            Event::Geometry {
                terminal,
                cell: Some(cell),
                ..
            } => self.cells = Some((*terminal, *cell)),
            Event::Host {
                spot: Some(spot), ..
            } => self.printed = Some(spot.clone()),
            Event::Host { host, did, .. } => {
                if let Some(what) = did.strip_prefix("failed ") {
                    let mut told = self.told.iter().rev();
                    if let Some(act) = told.find(|act| what.starts_with(&acts::name(act))) {
                        self.undone = Some((act.clone(), format!("{host} {did}")));
                    }
                }
            }
            Event::Keyboard {
                placement, frame, ..
            } => {
                let apart = matches!(placement, Placement::Floating | Placement::Split);
                self.floating = Some(*frame).filter(|frame| apart && frame.h > 0.);
            }
            Event::Drawn { part, rect, .. } => {
                // One that is scrolled out of its list has no size.
                let seen = rect.filter(|rect| rect.w > 0. && rect.h > 0.);
                match seen {
                    Some(rect) => {
                        if self.session.catalog().draws(part) {
                            self.drawn_once.insert(part.clone(), rect);
                        }
                        self.painted.insert(part.clone(), rect)
                    }
                    None => self.painted.remove(part),
                };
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
        if let Some(owner) = owner.filter(|_| self.strayed || !self.revert.is_empty()) {
            let mut options = std::mem::take(&mut self.revert);
            if std::mem::take(&mut self.strayed) && app.settings_values() != *owner {
                options.insert(acts::ALL.to_owned());
            }
            if !options.is_empty()
                && let Err(error) = acts::revert(app, &options, owner, cx)
            {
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
            // What the page asks for is there: nobody has to say so.
            Phase::Setup if self.session.is_ready(self.before) => self.ready(store, now),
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
                let mut arranged = self.arrange(app, store, owner_safe, now, cx);
                // The round that is over, the setting for the next one and that one
                // itself: the hand does not wait for three polls.
                for _ in 0..3 {
                    let Some(done) = arranged else {
                        return;
                    };
                    if !self.turn_cycle(store, done, ms) {
                        break;
                    }
                    arranged = self.arrange(app, store, owner_safe, now, cx);
                }
                if arranged.is_none() {
                    return;
                }
                if again {
                    self.judge();
                } else {
                    self.judge_in_turn();
                }
                let settled = self.standing == Standing::Settled;
                let may_end = settled || again && self.is_alone();
                let (at, back) = (self.session.position().0, self.session.is_back());
                if arranged == Some(true) && may_end && self.session.tick(ms) {
                    let next = self.session.position().0 == at + 1 && !back;
                    if settled && next && self.gesture().is_some_and(|one| one.goes_on) {
                        self.go_on(store, now);
                    } else {
                        self.arrive(store, now);
                    }
                }
            }
        }
    }

    /// What a cycle does by itself: takes a round as done, sets up the next one and
    /// asks for it. Whether it did anything.
    fn turn_cycle(&mut self, store: &mut Store, arranged: bool, ms: u64) -> bool {
        if self.gesture().is_none_or(|gesture| gesture.cycle.is_none()) {
            return false;
        }
        let turned = self.session.turn_cycle(arranged, ms);
        let moved = !turned.events.is_empty() || !turned.acts.is_empty();
        for event in turned.events {
            self.recorded(store, event);
        }
        self.acts.extend(turned.acts);
        self.revision += u64::from(moved);
        moved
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

    /// The owner's turn begins: only what happens from here on is evidence.
    fn start(&mut self, store: &mut Store, now: Instant) {
        self.phase = Phase::Doing;
        self.new_turn(now);
        self.stirred = now;
        self.acts.extend(std::mem::take(&mut self.autos));
        self.events = 0;
        self.judge();
        self.save(store);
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

    /// The next gesture goes on where this one passed: nothing is arranged, no option
    /// goes back and no sheet is closed until the last of them is over.
    fn go_on(&mut self, store: &mut Store, now: Instant) {
        self.acts.clear();
        self.waiting = None;
        self.undone = None;
        self.new_turn(now);
        self.guard_anew();
        self.tell_prompt();
        let prepare = self.gesture().map(|gesture| gesture.prepare.clone());
        let autos = prepare.into_iter().flatten();
        self.acts
            .extend(autos.filter(|act| matches!(act, Act::Auto { .. })));
        self.stirred = now;
        self.events = 0;
        self.judge();
        self.save(store);
    }

    /// What the running gesture keeps yebisu from doing, where nothing else of its
    /// preparation is done: nothing of the gesture before holds any more.
    fn guard_anew(&self) {
        guard::lift();
        let acts = self.gesture().map(|gesture| gesture.prepare.iter());
        for act in acts.into_iter().flatten() {
            match act {
                // The owner was asked for it when the gesture was arranged.
                Act::CallBack { after_ms } => drop(guard::call_back(*after_ms)),
                Act::StayHere => guard::stay(),
                _ => {}
            }
        }
    }

    /// The session put another gesture (or the same one again) up.
    fn arrive(&mut self, store: &mut Store, now: Instant) {
        self.acts.clear();
        self.waiting = None;
        self.told.clear();
        self.undone = None;
        guard::lift();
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
            // Its page is about nothing that is painted.
            self.about.clear();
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

    /// The owner did it and saw nothing come of it.
    pub(super) fn nothing_happened(&mut self, store: &mut Store, now: Instant) {
        if self.phase != Phase::Doing {
            return;
        }
        let stamped = self.session.nothing_happened(self.kit.clock.ms(now));
        self.recorded(store, stamped);
        self.judge();
    }

    /// The first answer counts: the card says afterwards what it means, so a
    /// second one would not be the owner's eye.
    pub(super) fn answer(
        &mut self,
        store: &mut Store,
        question: &str,
        choice: &str,
        now: Instant,
    ) -> Result<()> {
        if self.phase != Phase::Doing || self.session.answered(question).is_some() {
            return Ok(());
        }
        let ms = self.kit.clock.ms(now);
        match self.session.answer(question, choice, ms) {
            Ok(stamped) => self.recorded(store, stamped),
            // Its moment passed while the finger was on its way.
            Err(yebisu_check::Error::NotAsked(_)) => {}
            Err(error) => return Err(error.into()),
        }
        self.judge();
        Ok(())
    }

    /// Where the parts that the running gesture is about are painted, and the texts it
    /// wants touched or selected.
    pub(super) fn looked_at(&self) -> Vec<Rect> {
        self.places_of(&self.about)
    }

    /// Of these only what the word of a cycle on the card has the hand touch now.
    pub(super) fn asked_now(&self) -> Vec<Rect> {
        match self.session.asked_word() {
            Some(ask) => self.places_of(&touched(ask)),
            None => Vec::new(),
        }
    }

    fn places_of(&self, names: &BTreeSet<String>) -> Vec<Rect> {
        let painted = self.painted.iter();
        let parts = painted
            .filter(|(part, _)| {
                let named = |name: &String| match name.strip_suffix('*') {
                    Some(beginning) => part.starts_with(beginning),
                    None => name == *part,
                };
                names.iter().any(named)
            })
            .map(|(_, rect)| *rect);
        let texts = names.iter().filter_map(|one| one.strip_prefix("text:"));
        parts
            .chain(texts.flat_map(|text| self.place_of(text)))
            .collect()
    }

    /// The rows of a printed text, with the one above it and below it for the marks.
    fn place_of(&self, text: &str) -> Vec<Rect> {
        let (Some(spot), Some((area, cell))) = (&self.printed, &self.cells) else {
            return Vec::new();
        };
        let found = cells_of(spot, text.trim_end_matches('\n')).into_iter();
        found
            .flatten()
            .map(|Cells(row, first, last)| Rect {
                x: area.x + f32::from(first) * cell.w,
                y: area.y + (f32::from(row) - 1.) * cell.h,
                w: f32::from(last - first + 1) * cell.w,
                h: 3. * cell.h,
            })
            .collect()
    }

    /// Where a part was painted last, for a drawing of it.
    pub(super) fn painted(&self, part: &str) -> Option<Rect> {
        self.drawn_once.get(part).copied()
    }

    /// The build that the results name.
    pub(super) fn build(&self) -> &Build {
        &self.kit.build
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
}
