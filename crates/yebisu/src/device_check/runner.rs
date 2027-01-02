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
    runner_step::{Hosts, Phase, Run},
    store::{Reply, Store, Unfinished},
    tap::{self, Tape},
    view_model::{Card, Start, Summary, card, summary},
};
use crate::{Result, app::Smoke, settings::Values, shell::HerdrKind};
use gpui::{AppLifecyclePhase, Context};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_check::{
    catalog::{Catalog, Device, Planned, Program},
    event::Event,
};

#[path = "runner_pages.rs"]
mod pages;

/// How a session's directory is named: by its start in UTC.
pub(super) const STARTED: &str = "%Y%m%dT%H%M%SZ";

/// How a session gets its practice hosts; the tests give their own.
type StartHosts = fn() -> Result<Box<dyn Hosts>>;

/// What the card's buttons do.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Press {
    /// The first session for this device.
    Begin,
    /// Another one, by its name in the catalog.
    BeginOther(String),
    GoOn,
    /// Do a gesture that failed again, then go on.
    Redo(String),
    /// End the unfinished session: what was not reached is written down as that.
    End,
    /// Use the app: after a pause with a way back, otherwise without a session
    /// until the next launch.
    Normal,
    /// From the terminal back to the start page.
    Page,
    /// The stage's setup is done.
    Ready,
    /// The setup page's text for another app goes onto the pasteboard.
    Copy(String),
    SkipStage(&'static str),
    Again,
    Cannot(&'static str),
    /// The owner did it and nothing came of it.
    Nothing,
    /// Go on with the gesture as it stands: failed, or not observed.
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
    Start(Box<Page>),
    /// The owner paused and uses the terminal. A pill leads back to the page.
    Paused(Box<Page>),
    Running(Box<Run>),
    /// The session ended, and a gesture that failed can still be done again.
    Summary(Box<Run>, Box<Summary>),
}

/// The start page: what the last run left, and how the page shows it.
struct Page {
    found: Option<Unfinished>,
    start: Start,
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
    program: Option<Arc<Program>>,
    /// Only the sessions for this one are offered.
    pub(super) device: Device,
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
    waits: Option<Waits>,
}

/// A button that ends the attempt or says that nothing came, tapped while an image was
/// still on its way to a host. It is that attempt's: in the next one nobody would have
/// asked for it.
struct Waits {
    drawn: Drawn,
    press: Press,
    /// At the latest then.
    until: Instant,
    /// When yebisu had last something to send. What it sent takes a moment to arrive.
    busy: Instant,
}

/// So long an image may keep a button of the card waiting, and what comes behind it.
const IMAGE: Duration = Duration::from_secs(3);
const BEHIND: Duration = Duration::from_millis(100);

impl DeviceCheck {
    /// Whether the launch restore has to wait: only the session knows if a
    /// practice host is among what was open.
    pub(crate) fn deciding(&self) -> bool {
        matches!(self.mode, Mode::Loading { launch: true })
    }

    /// A button waits for an image that is on its way.
    #[cfg(test)]
    pub(super) fn holds_a_button(&self) -> bool {
        self.waits.is_some()
    }

    /// A page lies over the whole app, or is about to. What is typed then is meant
    /// for no host, least of all for one of the owner's that the launch brought
    /// back.
    pub(crate) fn covers(&self) -> bool {
        matches!(
            self.mode,
            Mode::Loading { .. } | Mode::Start(_) | Mode::Summary(..)
        )
    }

    /// Everything that was handed to the worker is on the disk.
    #[cfg(test)]
    pub(super) fn files_written(&self) -> bool {
        self.store.as_ref().is_none_or(Store::idle)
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

    /// Where a keyboard floats over the app.
    pub(super) fn floating(&self) -> Option<yebisu_check::event::Rect> {
        match &self.mode {
            Mode::Running(run) => run.floating,
            _ => None,
        }
    }

    /// Where the parts that the gesture looks at are painted.
    pub(super) fn looked_at(&self) -> Vec<yebisu_check::event::Rect> {
        match &self.mode {
            Mode::Running(run) => run.looked_at(),
            _ => Vec::new(),
        }
    }

    /// And where the hand has to go now.
    pub(super) fn asked_now(&self) -> Vec<yebisu_check::event::Rect> {
        match &self.mode {
            Mode::Running(run) => run.asked_now(),
            _ => Vec::new(),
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
                Reply::Lost => {
                    if let (Mode::Running(run), Some(store)) = (&mut self.mode, &mut self.store) {
                        run.record(store, Event::Lost { count: 1 }, now);
                        self.gap = true;
                        cx.notify();
                    }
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
            self.look.open();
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
        if let Mode::Running(run) = std::mem::take(&mut self.mode) {
            self.ended(run);
        }
        self.leave(app, cx);
        cx.notify();
    }

    /// The page after a session. Only results of this build can still grow.
    fn ended(&mut self, mut run: Box<Run>) {
        run.dismiss_hosts();
        let summary = summary(&run.session, *run.build() == auto::build());
        self.mode = Mode::Summary(run, Box::new(summary));
    }

    /// Gives back what the session borrowed.
    fn leave(&mut self, app: &mut Smoke, cx: &mut Context<Smoke>) {
        self.tape = None;
        super::guard::lift();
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

    fn press(
        &mut self,
        app: &mut Smoke,
        (drawn, press): (Drawn, Press),
        now: Instant,
        cx: &mut Context<Smoke>,
    ) {
        cx.notify();
        let result = match press {
            Press::Begin | Press::BeginOther(_) | Press::GoOn | Press::Redo(_) | Press::End => {
                self.press_page(app, press, now, cx)
            }
            Press::Normal | Press::Page | Press::Close => {
                self.turn_page(&press);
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
            Press::Copy(text) => {
                // The page stays as it is.
                let copy = yebisu_check::catalog::Act::CopyText { text };
                return run.copy_for_the_owner(app, &copy, cx);
            }
            Press::Ready => run.ready(store, now),
            Press::Again => run.again(store, now),
            Press::Cannot(reason) => run.close(store, Some(reason), now),
            Press::SkipStage(reason) => run.skip_stage(store, reason, now),
            Press::Keep => run.close(store, None, now),
            Press::Nothing => {
                // The card stays as it is, and says what became of it.
                run.nothing_happened(store, now);
                return Ok(());
            }
            Press::Answer { question, choice } => {
                return run.answer(store, &question, &choice, now);
            }
            Press::Pause => {
                run.pause(store, now);
                store.find();
                self.mode = Mode::Loading { launch: false };
                self.leave(app, cx);
            }
            Press::Begin
            | Press::BeginOther(_)
            | Press::GoOn
            | Press::Redo(_)
            | Press::End
            | Press::Normal
            | Press::Page
            | Press::Close => {}
        }
        self.fresh();
        Ok(())
    }

    fn make_card(&self, app: &Smoke) -> Option<Card> {
        match &self.mode {
            Mode::Off | Mode::Loading { launch: true } => None,
            Mode::Loading { .. } => self.card.clone(),
            Mode::Start(page) => Some(Card::Start(Start {
                ready: self.can_begin(app),
                ..page.start.clone()
            })),
            Mode::Paused(page) => Some(Card::Paused(page.start.resting())),
            Mode::Running(run) => card(run),
            Mode::Summary(_, summary) => Some(Card::Summary(Summary {
                ready: self.can_begin(app),
                ..(**summary).clone()
            })),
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

/// The sessions for this device, as the start page offers them.
fn offers(program: Option<&Program>, device: Device) -> Vec<&Planned> {
    let program = program.into_iter();
    program.flat_map(|one| one.offered(device)).collect()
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
        let program = match catalog.map(Program::only).map_or_else(Program::shipped, Ok) {
            Ok(program) => Some(Arc::new(program)),
            Err(error) => {
                warning = Some(error.to_string());
                None
            }
        };
        let device = auto::this_device();
        super::guard::start();
        self.device_check = DeviceCheck {
            mode: if store.is_some() {
                Mode::Loading { launch: true }
            } else {
                Mode::Start(Box::new(Page {
                    found: None,
                    start: Start::new(&offers(program.as_deref(), device), None, false),
                }))
            },
            root,
            store,
            // From the first moment: a relaunch belongs to its gesture.
            tape: Some(Tape::start()),
            program,
            device,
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
        if let Some(mut waits) = check.waits.take() {
            if self.sends_an_image() {
                waits.busy = now;
            }
            if now >= waits.until || now >= waits.busy + BEHIND {
                check.press(self, (waits.drawn, waits.press), now, cx);
            } else {
                check.waits = Some(waits);
            }
        }
        self.device_check = check;
    }

    fn sends_an_image(&self) -> bool {
        self.handoff.preparing || self.handoff.workers > 0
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
        let ends = matches!(
            press,
            Press::Again | Press::Cannot(_) | Press::Keep | Press::Nothing
        );
        if ends && self.sends_an_image() {
            check.waits = Some(Waits {
                drawn,
                press,
                until: now + IMAGE,
                busy: now,
            });
        } else {
            check.waits = None;
            check.press(self, (drawn, press), now, cx);
        }
        self.device_check = check;
    }
}

#[cfg(test)]
#[path = "runner_alone_tests.rs"]
mod alone_tests;
#[cfg(test)]
#[path = "runner_back_tests.rs"]
mod back_tests;
#[cfg(test)]
#[path = "runner_chain_tests.rs"]
mod chain_tests;
#[cfg(test)]
#[path = "runner_hour_tests.rs"]
mod hour_tests;
#[cfg(test)]
#[path = "runner_kill_tests.rs"]
mod kill_tests;
#[cfg(test)]
#[path = "runner_relaunch_tests.rs"]
mod relaunch_tests;
#[cfg(test)]
#[path = "runner_tests.rs"]
mod tests;
