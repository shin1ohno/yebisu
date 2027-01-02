//! The iPad between the hand and yebisu: its clock, its screen, and the places
//! where a test bends it or the app ([`Moment`]).
//!
//! The app runs as on a device: its own 33 ms poll, the real view, recorder,
//! runner and practice hosts. Time does not: the record's clock stands, and the
//! hand moves it on. [`Ipad::wait`] does that, and GPUI's clock with it, after
//! everything that was sent has arrived, so a gesture of a minute takes a second,
//! and however slow the machine is, a key repeats every 33 ms of the record.
//! What reads `Instant::now()` in the rest of the app, or waits in a practice
//! host (`delay`), does not skip: wait for its effect with [`Ipad::until`], in
//! which the record's clock stands. Only [`Ipad::settles`] lets it run.
use super::eyes::Sight;
use crate::{
    app::Smoke,
    device_check::{recorder::says, tap},
};
use gpui::{
    AppLifecyclePhase, Bounds, Context, Entity, Pixels, Point, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, Window, px, size,
};
use std::{
    ops::Range,
    time::{Duration, Instant},
};
use yebisu_check::event::{Event, Field, Outcome, Received, Stamped};

/// The app polls this often, and the SDK repeats a held key as often.
const FRAME: Duration = Duration::from_millis(33);
/// The hand looks at least this often before it gives up: on a busy machine the
/// threads of the practice hosts are as slow as its eyes.
const LOOKS: usize = 300;
/// A 13-inch iPad, upright.
const UPRIGHT: (f32, f32) = (1032., 1376.);

/// When a [`Bend`] happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Moment<'a> {
    /// The key is about to go down.
    Pressing(&'a str),
    /// The key is about to go up, or did.
    Releasing(&'a str),
    Released(&'a str),
    /// A held key repeated so often.
    Repeated(usize),
    /// A finger rested for long enough to be a hold, and is about to move.
    Held,
    /// The Edit menu opens, and the hand looks at its entries.
    Looking,
    /// Copy or Paste of UIKit's own is about to be picked, or was: `copy`, `paste`.
    Picking(&'a str),
    Picked(&'a str),
    /// UIKit is about to hand a text over, or did: a letter it types or a
    /// confirmation, counted from 1 within the gesture.
    BeforeText(usize),
    AfterText(usize),
    /// iPadOS is about to ask where the clause is.
    BeforeAsk,
    /// It has the answer, and the candidates are there.
    Asked,
    /// The window has its new size, and yebisu drew into it.
    Turned,
    /// yebisu dropped the marked text, and iPadOS noticed.
    Dropped,
}

/// A deliberate fault, in the app's state or in what UIKit does.
pub(super) type Bend = fn(&mut Ipad<'_>);

pub(super) type Bends = &'static [(Moment<'static>, Bend)];

/// Input on its way to the practice hosts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Traffic {
    sent: usize,
    arrived: usize,
}

pub(super) struct Ipad<'a> {
    pub(super) view: Entity<Smoke>,
    pub(super) cx: &'a mut VisualTestContext,
    pub(super) keyboard: super::keyboard::Keyboard,
    /// What the input method composes, and its selected clause in UTF-16.
    pub(super) composing: Option<(String, Range<usize>)>,
    /// Where iPadOS put the candidate window: by the last answer it got.
    pub(super) candidates: Option<Bounds<Pixels>>,
    /// How the marked text looked at its worst since it began.
    pub(super) marked_text: Sight,
    /// How long the hand waits for something to show.
    pub(super) patience: Duration,
    pub(super) bends: Bends,
    /// The window of the upright iPad, in the app's points.
    pub(super) screen: (f32, f32),
    /// UIKit keeps to itself what it types, or does not ask for places.
    pub(super) mute: bool,
    pub(super) deaf: bool,
    /// Something may be on its way, and what was given up as lost before.
    pub(super) busy: bool,
    lost: usize,
    /// Where the finger is that lies on the glass.
    finger: Option<Point<Pixels>>,
    /// So many moves of the hand from now it breaks off ([`Stopped`]).
    pub(super) stops_in: Option<usize>,
}

/// What a hand that breaks off in the middle of its play unwinds with.
pub(super) struct Stopped;

impl<'a> Ipad<'a> {
    pub(super) fn new(view: Entity<Smoke>, cx: &'a mut VisualTestContext, bends: Bends) -> Self {
        tap::tests::stop();
        Self {
            view,
            cx,
            keyboard: super::keyboard::Keyboard::default(),
            composing: None,
            candidates: None,
            marked_text: Sight::Whole,
            // A fault often keeps what the hand waits for from ever coming.
            patience: Duration::from_secs(if bends.is_empty() { 20 } else { 2 }),
            bends,
            screen: UPRIGHT,
            mute: false,
            deaf: false,
            busy: false,
            lost: 0,
            finger: None,
            stops_in: None,
        }
    }

    /// One move of the hand, unless it breaks off here.
    pub(super) fn moves(&mut self) {
        match &mut self.stops_in {
            None => {}
            Some(0) => {
                self.stops_in = None;
                // Not a failure, so no panic hook hears of it.
                std::panic::resume_unwind(Box::new(Stopped));
            }
            Some(left) => *left -= 1,
        }
    }

    /// One callback of UIKit, and the frame after it.
    pub(super) fn app<R>(
        &mut self,
        act: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> R,
    ) -> R {
        let view = self.view.clone();
        let done = self
            .cx
            .update(|window, cx| view.update(cx, |this, cx| act(this, window, cx)));
        self.cx.run_until_parked();
        done
    }

    pub(super) fn bend(&mut self, now: Moment<'_>) {
        for (at, bend) in self.bends {
            if *at == now {
                bend(self);
            }
        }
    }

    // ---- time

    /// The hand rests for `ms` on every clock.
    pub(super) fn wait(&mut self, ms: u64) {
        self.moves();
        for _ in 0..ms.div_ceil(33) {
            self.arrive();
            self.repeat_key();
            tap::tests::skip(FRAME);
            self.tick();
        }
        self.arrive();
    }

    /// The hand rests until the practice host `did` what a cue of the gesture
    /// asks. At most a frame of what follows is skipped.
    #[track_caller]
    pub(super) fn cue(&mut self, did: &str) {
        let done = |ipad: &mut Self| {
            let record = ipad.record();
            record
                .iter()
                .any(|event| matches!(&event.event, Event::Host { did: what, .. } if what == did))
        };
        for _ in 0..2000 {
            if done(self) {
                return;
            }
            self.wait(33);
        }
        panic!("no cue made the host {did}");
    }

    /// Nobody does anything for `ms`, and nothing is under way.
    pub(super) fn idle(&mut self, ms: u64) {
        self.arrive();
        for _ in 0..ms.div_ceil(1000) {
            tap::tests::skip(Duration::from_secs(1));
            self.tick();
        }
    }

    /// The app's own loop runs once, and what a Herdr 2 said of an image goes on.
    fn tick(&mut self) {
        crate::core::paste_test_support::pump();
        self.cx.executor().advance_clock(FRAME);
        self.cx.run_until_parked();
        self.look();
    }

    /// Waits until `done`, or says that it never came. The record's clock stands.
    pub(super) fn until(&mut self, done: impl FnMut(&mut Self) -> bool) -> bool {
        self.waits(Duration::ZERO, done)
    }

    /// Waits until `done` while the record's clock keeps up with time itself: the
    /// app's workers and the practice hosts cannot be hurried.
    pub(super) fn watches(&mut self, done: impl FnMut(&mut Self) -> bool) -> bool {
        tap::tests::run();
        let came = self.waits(Duration::ZERO, done);
        tap::tests::stand();
        came
    }

    /// Waits until `done` while the app is at rest: for what comes a while later.
    pub(super) fn rests_until(&mut self, done: impl FnMut(&mut Self) -> bool) -> bool {
        self.waits(FRAME, done)
    }

    /// Waits until `done` while the record's clock goes on for `pace` at most with
    /// each look, and never faster than time itself.
    fn waits(&mut self, pace: Duration, mut done: impl FnMut(&mut Self) -> bool) -> bool {
        let began = Instant::now();
        let mut looked = began;
        for look in 0.. {
            if done(self) {
                return true;
            }
            let now = Instant::now();
            if look >= LOOKS && now > began + self.patience {
                break;
            }
            tap::tests::skip(pace.min(now - looked));
            looked = now;
            self.tick();
            std::thread::sleep(Duration::from_millis(1));
        }
        false
    }

    /// [`Self::until`] for what no fault keeps away.
    #[track_caller]
    pub(super) fn must(&mut self, what: &str, done: impl FnMut(&mut Self) -> bool) {
        self.comes(what, Duration::ZERO, done);
    }

    /// [`Self::must`] for what comes only after the app was at rest for a while.
    #[track_caller]
    pub(super) fn settles(&mut self, what: &str, done: impl FnMut(&mut Self) -> bool) {
        self.comes(what, FRAME, done);
    }

    #[track_caller]
    fn comes(&mut self, what: &str, pace: Duration, done: impl FnMut(&mut Self) -> bool) {
        let patience = std::mem::replace(&mut self.patience, Duration::from_secs(60));
        let came = self.waits(pace, done);
        self.patience = patience;
        assert!(came, "timeout: {what}\n{}", self.rows().join("\n"));
    }

    /// Waits until the practice hosts have what yebisu sent, so no skipped time
    /// falls between the two.
    pub(super) fn arrive(&mut self) {
        if !std::mem::take(&mut self.busy) {
            return;
        }
        let lost = self.lost;
        let arrived = self.until(|ipad| {
            ipad.app(|this, _, cx| {
                this.poll_device_check(cx);
                this.poll_terminal(cx);
            });
            let now = traffic(&ipad.record());
            now.arrived + lost >= now.sent
        });
        if !arrived {
            let now = traffic(&self.record());
            self.lost = now.sent.saturating_sub(now.arrived);
        }
    }

    /// How much input of this gesture the practice hosts have.
    pub(super) fn arrived(&mut self) -> usize {
        traffic(&self.record()).arrived
    }

    /// The running gesture's events so far.
    pub(super) fn record(&mut self) -> Vec<Stamped> {
        let saved = self.app(|this, _, _| {
            let run = this.device_check.run();
            run.and_then(|run| run.session.saved())
        });
        saved.map_or_else(Vec::new, |saved| saved.record[saved.start..].to_vec())
    }

    // ---- glass

    /// A finger comes down and goes up at one place.
    pub(super) fn touch(&mut self, at: Point<Pixels>) {
        self.moves();
        self.contact(TouchPhase::Started, at);
        self.contact(TouchPhase::Ended, at);
    }

    /// The hand breaks off: the finger goes up where it is.
    pub(super) fn lifts_the_finger(&mut self) {
        if let Some(at) = self.finger {
            self.contact(TouchPhase::Ended, at);
        }
    }

    pub(super) fn contact(&mut self, phase: TouchPhase, position: Point<Pixels>) {
        let down = matches!(phase, TouchPhase::Started | TouchPhase::Moved);
        self.finger = down.then_some(position);
        self.cx.simulate_event(TouchEvent {
            id: TouchId(1),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
    }

    /// A finger taps the terminal where nothing lies over it.
    pub(super) fn tap_terminal(&mut self) {
        let area = self.app(|this, _, _| this.terminal.geometry.grid);
        self.touch(Point::new(
            area.center().x,
            area.top() + area.size.height * 0.3,
        ));
    }

    pub(super) fn upright(&mut self) {
        let (width, height) = self.screen;
        self.cx.simulate_resize(size(px(width), px(height)));
        self.cx.run_until_parked();
    }

    /// The owner goes to the Home Screen, or comes back.
    pub(super) fn leave(&mut self) {
        self.lifecycle(&[AppLifecyclePhase::Inactive, AppLifecyclePhase::Background]);
    }

    pub(super) fn come_back(&mut self) {
        self.lifecycle(&[AppLifecyclePhase::Foreground, AppLifecyclePhase::Active]);
    }

    /// The owner locks the iPad for so long, longer than the ten seconds after which its
    /// protected files close.
    pub(super) fn lock(&mut self, ms: u64) {
        const CLOSES: u64 = 10_000;
        self.leave();
        self.idle(CLOSES.min(ms));
        says::locked(true);
        self.idle(ms.saturating_sub(CLOSES));
        says::locked(false);
        self.come_back();
    }

    /// The owner turns the iPad's Wi-Fi off or on in Control Center, which takes the
    /// front away for a moment.
    pub(super) fn wifi(&mut self, on: bool) {
        self.away_for_a_moment(|ipad| {
            says::wifi(on);
            ipad.wait(500);
        });
    }

    /// Something of iPadOS's lies over the app while `does` happens.
    pub(super) fn away_for_a_moment(&mut self, does: impl FnOnce(&mut Self)) {
        self.lifecycle(&[AppLifecyclePhase::Inactive]);
        does(self);
        self.lifecycle(&[AppLifecyclePhase::Active]);
    }

    /// GPUI's test platform has no lifecycle, so this calls what the app and the
    /// session registered for it, in that order.
    fn lifecycle(&mut self, phases: &[AppLifecyclePhase]) {
        for phase in phases {
            self.app(|this, _, cx| {
                this.lifecycle(*phase, cx);
                this.device_check_lifecycle(*phase, cx);
            });
        }
    }

    /// The hand turns the iPad by a quarter. iPadOS lays the window out, and
    /// asks where the clause is once more when it is at rest.
    pub(super) fn turn(&mut self) {
        let now = self.cx.update(|window, _| window.viewport_size());
        self.cx.simulate_resize(size(now.height, now.width));
        self.cx.run_until_parked();
        self.bend(Moment::Turned);
        self.must("a frame of the new size", |ipad| {
            ipad.app(|this, _, _| {
                this.refresh_terminal_input();
                this.terminal.input.ready
            })
        });
        self.wait(500);
        self.ask();
        self.wait(1500);
    }
}

fn traffic(record: &[Stamped]) -> Traffic {
    let mut all = Traffic::default();
    for event in record {
        match &event.event {
            Event::Commit {
                field: Field::Terminal,
                text,
                accepted: true,
                ..
            } => all.sent += text.chars().count(),
            Event::Key {
                outcome: Outcome::Terminal,
                ..
            } => all.sent += 1,
            Event::Received { what, .. } => {
                all.arrived += match what {
                    Received::Text(text) => text.chars().count(),
                    _ => 1,
                }
            }
            _ => {}
        }
    }
    all
}
