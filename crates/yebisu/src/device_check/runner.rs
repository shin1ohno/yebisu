//! Runs the guided session inside the app (docs/device-session.md): owns the
//! tape, the session, the practice hosts and the files, and gives the card
//! what it draws.
//!
//! Every 33 ms: take what was recorded, hand it to the session and the log,
//! do what the gesture's cues ask for, and close a gesture that settled. The
//! owner's hosts and settings are borrowed: [`Owner`] follows them until they
//! are back.
use super::{
    acts, auto,
    practice::{self, Practice},
    recorder,
    runner_step::{Clock, End, Hosts, Kit, Phase, Run, expects_relaunch},
    store::{OwnersCopy, Reply, Store, Unfinished},
    tap::{self, Tape},
    view_model::{Card, Left, Start, card},
};
use crate::{Result, app::Smoke, settings::Values, shell::HerdrKind};
use gpui::{AppLifecyclePhase, Context};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_check::{
    catalog::Catalog,
    event::Event,
    result::Environment,
    session::{Saved, Session},
};

/// A gesture that asks for a relaunch goes on by itself when the app is back
/// within this time; later the owner has moved on and chooses.
const RELAUNCH_LIMIT: Duration = Duration::from_secs(600);

/// How a session's directory is named: by its start in UTC.
pub(super) const STARTED: &str = "%Y%m%dT%H%M%SZ";

/// How a session gets its practice hosts; the tests give their own.
type StartHosts = fn() -> Result<Box<dyn Hosts>>;

/// What the card's buttons do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Press {
    Begin,
    GoOn,
    /// Use the app without a session until the next launch.
    Normal,
    /// The stage's setup is done.
    Ready,
    SkipStage(&'static str),
    Again,
    Cannot(&'static str),
    /// Keep the gesture's failure and go on.
    Keep,
    Answer {
        question: String,
        choice: String,
    },
    Pause,
    Close,
}

/// The gesture and attempt a card was drawn for; `None` before a session.
pub(super) type Drawn = Option<(String, u32)>;

#[derive(Default)]
enum Mode {
    /// Not a session build's launch, or the owner chose the normal app.
    #[default]
    Off,
    /// The worker looks for what the last run left. `launch` is false after a
    /// pause, when nothing goes on by itself.
    Loading {
        launch: bool,
    },
    Start(Option<Box<Unfinished>>),
    Running(Box<Run>),
    /// The session ended; its last card stays.
    Summary,
}

/// The owner's settings.
#[derive(Default)]
enum Owner {
    /// In the app, as the owner left them.
    #[default]
    InPlace,
    /// Kept beside the session; `safe` once they are on the disk.
    Kept { values: Box<Values>, safe: bool },
    /// To be given back as soon as the app has read its settings file.
    Due(PathBuf, Box<Values>),
    /// Given back; the copy goes once the file holds them.
    Returned(PathBuf),
}

/// The field on [`Smoke`].
#[derive(Default)]
pub(crate) struct DeviceCheck {
    mode: Mode,
    root: PathBuf,
    dir: PathBuf,
    store: Option<Store>,
    tape: Option<Tape>,
    catalog: Option<Arc<Catalog>>,
    start_hosts: Option<StartHosts>,
    owner: Owner,
    /// What the owner looked at before the session.
    owners_view: Option<(String, HerdrKind)>,
    /// Why the disk or the catalog refused.
    warning: Option<String>,
    /// Records were lost, so nothing of this attempt can pass any more.
    gap: bool,
    /// This process, as `launch` events name it.
    pub(super) pid: u32,
    /// Ends with the view.
    _lifecycle: Option<gpui::Subscription>,
    /// Time to finish writing after the app left the screen.
    #[cfg(target_os = "ios")]
    background: Option<herdr_uikit::BackgroundTask>,
    /// What the card shows; made here, drawn by `view`. A running session's
    /// belongs to this revision of it.
    pub(super) card: Option<Card>,
    revision: Option<u64>,
    pub(super) look: super::view::Look,
}

impl DeviceCheck {
    /// Whether the launch restore has to wait: only the session knows if a
    /// practice host is among what was open.
    pub(crate) fn deciding(&self) -> bool {
        matches!(self.mode, Mode::Loading { launch: true })
    }

    #[cfg(test)]
    pub(super) fn run(&self) -> Option<&Run> {
        match &self.mode {
            Mode::Running(run) => Some(run),
            _ => None,
        }
    }

    /// The last event that the record has, while a session runs.
    pub(super) fn recorded(&self) -> Option<u64> {
        match &self.mode {
            Mode::Running(run) => Some(run.written()),
            _ => None,
        }
    }

    /// Where text is being composed, for the card to keep clear of.
    pub(super) fn composing(&self) -> Option<yebisu_check::event::Rect> {
        match &self.mode {
            Mode::Running(run) => run.composing,
            _ => None,
        }
    }

    fn active(&self) -> bool {
        !matches!(self.mode, Mode::Off)
            || !matches!(self.owner, Owner::InPlace)
            || self.store.as_ref().is_some_and(|store| !store.idle())
    }

    fn poll(&mut self, app: &mut Smoke, now: Instant, cx: &mut Context<Smoke>) {
        if !self.active() {
            // Nothing is left to write: the worker ends with its queue.
            self.store = None;
            return;
        }
        let replies = self.store.as_mut().map(|store| {
            store.flush();
            store.replies()
        });
        for reply in replies.unwrap_or_default() {
            match reply {
                Reply::Found(unfinished, owner) => {
                    self.found(app, unfinished, owner, now);
                    if !matches!(self.mode, Mode::Running(_)) {
                        // Of a session that was killed in the middle.
                        acts::forget_layouts(cx);
                        acts::forget_pins(app, cx);
                    }
                }
                Reply::OwnerKept => {
                    if let Owner::Kept { safe, .. } = &mut self.owner {
                        *safe = true;
                    }
                }
                Reply::Failed(why) => {
                    self.warning = Some(why);
                    cx.notify();
                }
            }
        }
        self.give_back(app, cx);
        self.advance(app, now, cx);
        #[cfg(target_os = "ios")]
        if self.store.as_ref().is_none_or(Store::idle) {
            self.background = None;
        }
        self.redraw(app, cx);
    }

    /// The running session, one step on.
    fn advance(&mut self, app: &mut Smoke, now: Instant, cx: &mut Context<Smoke>) {
        let events = match &self.tape {
            // The queue keeps what a relaunch recorded until it is known
            // whether a session goes on.
            Some(tape) if !matches!(self.mode, Mode::Loading { .. }) => tape.take(),
            _ => Vec::new(),
        };
        let (Mode::Running(run), Some(store)) = (&mut self.mode, &mut self.store) else {
            return;
        };
        let mut gap = false;
        for (at, event) in events {
            gap |= matches!(event, Event::Lost { .. });
            run.record(store, event, at);
        }
        let lost = store.take_lost();
        if lost > 0 {
            gap = true;
            run.record(store, Event::Lost { count: lost }, now);
        }
        if gap {
            self.gap = true;
            // A screen fact may be among them: the next draw records all.
            recorder::afresh();
            cx.notify();
        }
        let owner = match &self.owner {
            Owner::Kept { values, safe: true } => Some(&**values),
            _ => None,
        };
        let drawn = run.drawn();
        let broken = matches!(run.phase, Phase::Broken(_));
        run.poll(app, store, owner, now, cx);
        for host in &run.opened {
            acts::list(app, &practice::address(host));
        }
        if run.drawn() != drawn {
            self.fresh();
        } else if !broken && matches!(run.phase, Phase::Broken(_)) {
            // The owner has to see that; an open list of reasons stays.
            self.look.pill = false;
        }
        self.end_if_finished(app, cx);
    }

    /// Another gesture or attempt is on the card.
    fn fresh(&mut self) {
        self.look.reset();
        self.gap = false;
    }

    fn end_if_finished(&mut self, app: &mut Smoke, cx: &mut Context<Smoke>) {
        if !matches!(&self.mode, Mode::Running(run) if run.gesture().is_none()) {
            return;
        }
        // The summary is drawn from the session once, then the session goes.
        self.card = self.make_card(app);
        self.mode = Mode::Summary;
        self.leave(app, cx);
        cx.notify();
    }

    /// Gives back what the session borrowed.
    fn leave(&mut self, app: &mut Smoke, cx: &mut Context<Smoke>) {
        self.tape = None;
        acts::leave(app, self.owners_view.take().as_ref(), cx);
        practice::end();
        if let Owner::Kept { values, .. } = std::mem::take(&mut self.owner) {
            self.owner = Owner::Due(self.dir.clone(), values);
        }
        self.give_back(app, cx);
    }

    fn give_back(&mut self, app: &mut Smoke, cx: &mut Context<Smoke>) {
        let Some(settings) = &app.settings else {
            return;
        };
        match &self.owner {
            Owner::Due(dir, values) if settings.loaded() => {
                let dir = dir.clone();
                acts::restore(app, values, cx);
                self.owner = Owner::Returned(dir);
            }
            Owner::Returned(dir) if settings.ready() => {
                if let Some(store) = &mut self.store {
                    store.owner_restored(dir.clone());
                }
                self.owner = Owner::InPlace;
            }
            _ => {}
        }
    }

    fn found(
        &mut self,
        app: &mut Smoke,
        unfinished: Option<Box<Unfinished>>,
        owner: Option<Box<OwnersCopy>>,
        now: Instant,
    ) {
        let Mode::Loading { launch } = self.mode else {
            return;
        };
        let unfinished = unfinished.and_then(|found| match self.session_of(&found) {
            Ok(_) => Some(found),
            Err(error) => {
                self.warning = Some(error.to_string());
                None
            }
        });
        let goes_on = launch
            && unfinished.as_ref().is_some_and(|found| {
                found.at.hands
                    && left(found)
                    && found.idle < RELAUNCH_LIMIT
                    && found.build.as_ref() == Some(&auto::build())
                    && self
                        .session_of(found)
                        .is_ok_and(|session| session.gesture().is_some_and(expects_relaunch))
            });
        let owner = owner.map(|owner| *owner);
        match unfinished {
            Some(found) if goes_on => {
                // The options the gesture set are part of what it looks at.
                self.owner = owner.map_or(Owner::InPlace, |(_, values)| Owner::Kept {
                    values: Box::new(values),
                    safe: true,
                });
                if let Err(error) = self.go_on_inside(app, &found, now) {
                    self.warning = Some(error.to_string());
                    if let Owner::Kept { values, .. } = std::mem::take(&mut self.owner) {
                        self.owner = Owner::Due(found.dir.clone(), values);
                    }
                    self.mode = Mode::Start(Some(found));
                }
            }
            unfinished => {
                // After a pause they are on their way back already.
                if launch && let Some((dir, values)) = owner {
                    self.owner = Owner::Due(dir, Box::new(values));
                }
                self.mode = Mode::Start(unfinished);
            }
        }
    }

    /// The unfinished session with the events its state missed.
    fn session_of(&self, found: &Unfinished) -> Result<Session> {
        let mut saved = found.saved.clone();
        if let Some(last) = found.tail.last() {
            saved.next_seq = last.seq + 1;
            saved.ms = last.ms;
            saved.record.extend(found.tail.iter().cloned());
        }
        Ok(Session::resume(self.catalog()?.clone(), saved)?)
    }

    fn catalog(&self) -> Result<&Catalog> {
        self.catalog.as_deref().ok_or_else(no_catalog)
    }

    fn kit(&self, now: Instant, base: u64) -> Result<Kit> {
        let start = self.start_hosts.unwrap_or(start_hosts);
        Ok(Kit {
            hosts: start()?,
            build: auto::build(),
            dir: self.dir.clone(),
            catalog: self.catalog.clone().ok_or_else(no_catalog)?,
            clock: Clock { origin: now, base },
            pid: self.pid,
        })
    }

    /// Inside the running gesture, right after the launch it asked for.
    fn go_on_inside(&mut self, app: &mut Smoke, found: &Unfinished, now: Instant) -> Result<()> {
        let session = self.session_of(found)?;
        self.dir.clone_from(&found.dir);
        let kit = self.kit(now, base_after(&session, found))?;
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        store.go_on(found.dir.clone(), found.length);
        let written = last_seq(&session);
        let run = Run::relaunched(session, written, kit, store);
        // In the list before the launch restore asks whether they are saved.
        for host in &run.opened {
            acts::list(app, &practice::address(host));
        }
        self.mode = Mode::Running(Box::new(run));
        Ok(())
    }

    /// From the start page: a new session, or the unfinished one from the
    /// beginning of its gesture.
    fn begin(
        &mut self,
        app: &mut Smoke,
        found: Option<Unfinished>,
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let mut base = 0;
        let mut go_on = None;
        let mut end = End::Apart;
        let session = match found {
            None => Session::new(self.catalog()?.clone(), 0),
            Some(found) if found.build.as_ref() == Some(&auto::build()) => {
                let session = self.session_of(&found)?;
                base = base_after(&session, &found);
                end = if crashed(&found) {
                    End::Crashed
                } else if found.at.failed {
                    End::Failed
                } else {
                    End::Apart
                };
                go_on = Some((found.dir, found.length));
                session
            }
            // Results name one build, so another build begins its own record
            // at the gesture where the old one stopped.
            Some(found) => Session::resume(
                self.catalog()?.clone(),
                Saved {
                    attempt: 1,
                    next_seq: 1,
                    ms: 0,
                    results: Vec::new(),
                    record: Vec::new(),
                    start: 0,
                    ..found.saved
                },
            )?,
        };
        let name = chrono::Utc::now().format(STARTED).to_string();
        self.dir = match &go_on {
            Some((dir, _)) => dir.clone(),
            None => self.root.join(&name),
        };
        let kit = self.kit(now, base)?;
        let Some(store) = &mut self.store else {
            return Ok(());
        };
        // What the start page saw is no part of the session.
        if let Some(tape) = &self.tape {
            drop(tape.take());
        } else {
            self.tape = Some(Tape::start());
        }
        recorder::afresh();
        let written = match go_on {
            Some((dir, length)) => {
                store.go_on(dir, length);
                last_seq(&session)
            }
            None => {
                store.begin(name);
                0
            }
        };
        let values = app.settings_values();
        store.keep_owner(values.clone());
        self.owner = Owner::Kept {
            values: Box::new(values),
            safe: false,
        };
        self.owners_view = acts::owners_view(app);
        self.mode = Mode::Running(Box::new(Run::new(session, written, kit, end, store)));
        self.fresh();
        cx.notify();
        Ok(())
    }

    fn press(
        &mut self,
        app: &mut Smoke,
        (drawn, press): (Drawn, Press),
        now: Instant,
        cx: &mut Context<Smoke>,
    ) {
        cx.notify();
        let result = match press {
            Press::Begin | Press::GoOn => {
                match std::mem::take(&mut self.mode) {
                    Mode::Start(found) if self.can_begin(app) => {
                        let found = found.filter(|_| press == Press::GoOn);
                        let begun = self.begin(app, found.map(|found| *found), now, cx);
                        if let (Err(_), Some(store)) = (&begun, &mut self.store) {
                            // The start page again, with what is on the disk.
                            store.find();
                            self.mode = Mode::Loading { launch: false };
                        }
                        begun
                    }
                    other => {
                        self.mode = other;
                        Ok(())
                    }
                }
            }
            Press::Normal | Press::Close => {
                self.mode = Mode::Off;
                self.tape = None;
                practice::end();
                Ok(())
            }
            press => self.press_running(app, (drawn, press), now, cx),
        };
        if let Err(error) = result {
            self.warning = Some(error.to_string());
        }
        self.end_if_finished(app, cx);
        self.redraw(app, cx);
    }

    fn press_running(
        &mut self,
        app: &mut Smoke,
        (drawn, press): (Drawn, Press),
        now: Instant,
        cx: &mut Context<Smoke>,
    ) -> Result<()> {
        let (Mode::Running(run), Some(store)) = (&mut self.mode, &mut self.store) else {
            return Ok(());
        };
        // The gesture closed between the draw and the tap: the tap was not
        // meant for the one after it.
        if drawn != run.drawn() {
            return Ok(());
        }
        match press {
            Press::Ready => run.ready(store, now),
            Press::Again => run.again(store, now),
            Press::Cannot(reason) => run.close(store, Some(reason), now),
            Press::SkipStage(reason) => run.skip_stage(store, reason, now),
            Press::Keep => run.close(store, None, now),
            Press::Answer { question, choice } => {
                return run.answer(store, &question, &choice, now);
            }
            Press::Pause => {
                run.pause(store, now);
                store.find();
                self.mode = Mode::Loading { launch: false };
                self.leave(app, cx);
            }
            Press::Begin | Press::GoOn | Press::Normal | Press::Close => {}
        }
        self.fresh();
        Ok(())
    }

    /// The saved hosts and settings are read, and no session's settings are
    /// still in place of the owner's.
    fn can_begin(&self, app: &Smoke) -> bool {
        matches!(self.owner, Owner::InPlace)
            && self.store.is_some()
            && app.setup.loaded
            && app.settings.as_ref().is_some_and(|host| host.loaded())
            && self
                .catalog()
                .is_ok_and(|catalog| !catalog.gestures.is_empty())
    }

    fn make_card(&self, app: &Smoke) -> Option<Card> {
        match &self.mode {
            Mode::Off | Mode::Loading { launch: true } => None,
            Mode::Loading { .. } => self.card.clone(),
            Mode::Start(found) => Some(Card::Start(Start::new(
                self.catalog.as_deref(),
                found.as_deref().map(|found| Left {
                    saved: &found.saved,
                    same_build: found.build.as_ref() == Some(&auto::build()),
                    crashed: crashed(found),
                }),
                self.can_begin(app),
            ))),
            Mode::Running(run) => card(run),
            Mode::Summary => self.card.clone(),
        }
    }

    fn redraw(&mut self, app: &Smoke, cx: &mut Context<Smoke>) {
        let revision = match &self.mode {
            Mode::Running(run) => Some(run.revision()),
            _ => None,
        };
        if revision.is_some() && revision == self.revision {
            return;
        }
        self.revision = revision;
        let card = self.make_card(app);
        if self.card != card {
            self.card = card;
            cx.notify();
        }
    }

    /// What is wrong with the record, for the card.
    pub(super) fn warning(&self) -> Option<String> {
        if self.gap {
            return Some("記録が一部欠けました。「もう一度」でやり直してください。".to_owned());
        }
        let why = self.warning.as_deref()?;
        Some(format!("記録に問題があります：{why}"))
    }

    pub(super) fn lifecycle(&mut self, phase: AppLifecyclePhase) {
        let leaves = match phase {
            AppLifecyclePhase::Active => false,
            // On the way back, and it has left until the app is there.
            AppLifecyclePhase::Foreground => return,
            _ => true,
        };
        if let (Mode::Running(run), Some(store)) = (&mut self.mode, &mut self.store) {
            if leaves {
                run.leave();
            } else if !run.come_back() {
                return;
            }
            run.save(store);
            #[cfg(target_os = "ios")]
            if leaves && self.background.is_none() {
                self.background = herdr_uikit::BackgroundTask::begin("Saving the device session");
            }
        }
    }
}

fn no_catalog() -> crate::Error {
    crate::Error::DeviceCheck("no catalog".into())
}

/// Whether the last process ended the way an owner ends it: after the app had
/// left the screen. A Mac window can end while it is in front.
fn left(found: &Unfinished) -> bool {
    found.at.left || auto::environment() == Environment::Mac
}

/// Whether it ended by itself in the owner's turn.
fn crashed(found: &Unfinished) -> bool {
    found.at.hands && !left(found)
}

fn base_after(session: &Session, found: &Unfinished) -> u64 {
    let ms = session.saved().map_or(0, |saved| saved.ms);
    ms.saturating_add(u64::try_from(found.idle.as_millis()).unwrap_or(0))
}

fn last_seq(session: &Session) -> u64 {
    session
        .saved()
        .map_or(0, |saved| saved.next_seq.saturating_sub(1))
}

impl Hosts for Practice {
    fn act(&self, act: &yebisu_check::catalog::Act) -> Result<bool> {
        Self::act(self, act)
    }
}

/// The hosts of this process, which stay until the session gives them up.
struct Kept {
    practice: Practice,
    fresh: bool,
}

impl Hosts for Kept {
    fn act(&self, act: &yebisu_check::catalog::Act) -> Result<bool> {
        self.practice.act(act)
    }
    fn fresh(&self) -> bool {
        self.fresh
    }
}

fn start_hosts() -> Result<Box<dyn Hosts>> {
    let (practice, fresh) = Practice::keep();
    Ok(Box::new(Kept { practice, fresh }))
}

impl Smoke {
    /// At launch in a session build: the start page, or right on inside a
    /// gesture that asked for the relaunch.
    #[cfg(all(target_os = "ios", feature = "device-check"))]
    pub(crate) fn start_device_check(&mut self, cx: &mut Context<Self>) {
        let Some(home) = std::env::var_os("HOME") else {
            return;
        };
        let root = PathBuf::from(home).join("Documents").join("device-check");
        self.start_device_check_in(root, None, None, cx);
    }

    /// `catalog` and `hosts` stand in for the shipped ones in tests.
    pub(super) fn start_device_check_in(
        &mut self,
        root: PathBuf,
        catalog: Option<Catalog>,
        hosts: Option<StartHosts>,
        cx: &mut Context<Self>,
    ) {
        let weak = cx.weak_entity();
        let lifecycle = cx.on_app_lifecycle(move |phase, cx| {
            let _ = weak.update(cx, |this, cx| this.device_check_lifecycle(phase, cx));
        });
        let (store, mut warning) = match Store::start(root.clone()) {
            Ok(store) => (Some(store), None),
            Err(error) => (None, Some(error.to_string())),
        };
        let catalog = match catalog.map_or_else(Catalog::shipped, Ok) {
            Ok(catalog) => Some(Arc::new(catalog)),
            Err(error) => {
                warning = Some(error.to_string());
                None
            }
        };
        self.device_check = DeviceCheck {
            mode: if store.is_some() {
                Mode::Loading { launch: true }
            } else {
                Mode::Start(None)
            },
            root,
            store,
            // From the first moment: a relaunch belongs to its gesture.
            tape: Some(Tape::start()),
            catalog,
            start_hosts: hosts,
            warning,
            pid: std::process::id(),
            _lifecycle: Some(lifecycle),
            ..DeviceCheck::default()
        };
        cx.notify();
    }

    /// The sidebar has read its pins, which may take longer than finding the
    /// session that left some. One that goes on keeps them.
    pub(crate) fn forget_left_pins(&mut self, cx: &mut Context<Self>) {
        if !matches!(
            self.device_check.mode,
            Mode::Loading { launch: true } | Mode::Running(_)
        ) {
            acts::forget_pins(self, cx);
        }
    }

    /// The app has heard of `phase` already, and what it did about it is among
    /// the events of the next poll.
    pub(super) fn device_check_lifecycle(
        &mut self,
        phase: AppLifecyclePhase,
        cx: &mut Context<Self>,
    ) {
        if !matches!(
            phase,
            AppLifecyclePhase::Active | AppLifecyclePhase::Foreground
        ) && let Mode::Running(run) = &mut self.device_check.mode
        {
            run.leave();
        }
        self.poll_device_check(cx);
        self.device_check.lifecycle(phase);
    }

    /// Called first in the 33 ms poll.
    pub(crate) fn poll_device_check(&mut self, cx: &mut Context<Self>) {
        self.poll_device_check_at(tap::now(), cx);
    }

    pub(super) fn poll_device_check_at(&mut self, now: Instant, cx: &mut Context<Self>) {
        let mut check = std::mem::take(&mut self.device_check);
        check.poll(self, now, cx);
        self.device_check = check;
    }

    /// A button of the card that showed the gesture `drawn`.
    pub(super) fn press_device_check(
        &mut self,
        drawn: Drawn,
        press: Press,
        cx: &mut Context<Self>,
    ) {
        // What came before the tap was recorded before it.
        let now = tap::now();
        let mut check = std::mem::take(&mut self.device_check);
        check.poll(self, now, cx);
        check.press(self, (drawn, press), now, cx);
        self.device_check = check;
    }
}

#[cfg(test)]
#[path = "runner_alone_tests.rs"]
mod alone_tests;
#[cfg(test)]
#[path = "runner_relaunch_tests.rs"]
mod relaunch_tests;
#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
