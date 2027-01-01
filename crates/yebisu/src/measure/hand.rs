//! What the owner's hand does, as the comparison page tells it: a tap, a
//! scroll or a key, when the finger came down, where, and on which control.
//!
//! GPUI offers every finger that comes down as the start of a drag, before it
//! knows what it becomes; a tap and a pan are told later and take that moment.
//! The software keyboard is UIKit's: of its keys the app learns only what
//! they do to the text, and a key is told as that, never as which.
use super::{
    Recorder, here,
    line::{KEYS, Line, Ms, Touch},
    now, places,
};
use crate::shell::{HerdrKind, herdr2_frame::session::split_pane_identity, sidebar::AgentIdentity};
use gpui::{
    AnyElement, DispatchPhase, Hitbox, HitboxBehavior, LongPressEvent, MouseDownEvent, Pixels,
    Point, ScrollEvent, TouchDragEvent, TouchPhase, Window, canvas, prelude::*,
};
use std::cell::RefCell;

/// A finger that travelled farther scrolls, points: the page's own rule.
const TAP: f32 = 10.;
/// One press of a key can reach the app in two calls, this close together.
const SAME_KEY: Ms = 30;
/// Notches of a wheel closer than this are one scroll.
const WHEEL: Ms = 300;
/// What is sent later than this after a touch came down was not its doing.
const CAUSE: Ms = 2_000;
/// Whoever types again after this has begun anew.
const PAUSE: Ms = 20_000;

/// A control of the last frame.
struct Mark {
    on: &'static str,
    /// Its number is looked up when it is hit: a frame can be older than it.
    agent: Option<AgentIdentity>,
    at: Hitbox,
}

/// Keys without anything else between them.
#[derive(Clone, Copy, Debug)]
struct Run {
    first: Ms,
    last: Ms,
    count: u32,
    /// The recorder's lines when it began.
    lines: u64,
    to: Option<(u32, Ms)>,
}

/// A finger that is down.
#[derive(Clone, Copy, Debug)]
struct Finger {
    at: Ms,
    place: Point<Pixels>,
    on: &'static str,
    agent: Option<u32>,
}

#[derive(Default)]
struct Hand {
    /// Painted in order, so of two that were hit the last is the inner one.
    marks: Vec<Mark>,
    finger: Option<Finger>,
    wheel: Ms,
    run: Option<Run>,
    /// When the last touch came down: what it starts is its doing.
    touched: Ms,
}

thread_local! {
    /// The drawing thread's.
    static HAND: RefCell<Hand> = RefCell::default();
}

/// Marks a control for the touches that are told, when any are. Add it as a
/// child of the control: it covers it, takes no touch and has no size in the
/// layout.
pub(crate) fn mark(on: &'static str) -> Option<AnyElement> {
    here().is_on().then(|| marker(places::plain(on), None))
}

/// `mark` for a control that belongs to an agent.
pub(crate) fn of_agent(on: &'static str, id: &AgentIdentity) -> Option<AnyElement> {
    here().is_on().then(|| marker(on, Some(id.clone())))
}

/// The number of an agent in the open file, and whether it waits.
pub(super) fn number(recorder: &Recorder, id: &AgentIdentity) -> Option<(u32, bool)> {
    let (session, address) = match id.kind {
        HerdrKind::Herdr1 => (super::view::HERDR_1, id.pane.as_str()),
        HerdrKind::Herdr2 => split_pane_identity(&id.pane),
    };
    recorder.agent(&id.host, session, address)
}

fn marker(on: &'static str, agent: Option<AgentIdentity>) -> AnyElement {
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, at, _, _| {
            HAND.with_borrow_mut(|hand| hand.marks.push(Mark { on, agent, at }));
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// A key was pressed, on either keyboard.
pub(crate) fn key() {
    let recorder = here();
    if recorder.is_on() {
        HAND.with_borrow_mut(|hand| hand.key(&recorder, now()));
    }
}

/// Input went to an agent that waits: whatever the hand did last sent it.
pub(super) fn sent(recorder: &Recorder, agent: u32) {
    HAND.with_borrow_mut(|hand| hand.sent(recorder, agent, now()));
}

/// Ends a run of keys that something else has followed.
pub(super) fn rest(recorder: &Recorder, over: bool) {
    HAND.with_borrow_mut(|hand| {
        let followed = |run: &Run| run.lines != recorder.lines() || now() - run.last > PAUSE;
        if over || hand.run.as_ref().is_some_and(followed) {
            hand.end_run(recorder);
        }
    });
}

impl Hand {
    fn key(&mut self, recorder: &Recorder, at: Ms) {
        if let Some(run) = &mut self.run {
            if at - run.last <= SAME_KEY {
                run.last = at;
                return;
            }
            if run.lines == recorder.lines() && at - run.last <= PAUSE {
                run.last = at;
                run.count += 1;
                return;
            }
        }
        self.end_run(recorder);
        self.run = Some(Run {
            first: at,
            last: at,
            count: 1,
            lines: recorder.lines(),
            to: None,
        });
    }

    fn end_run(&mut self, recorder: &Recorder) {
        if let Some(run) = self.run.take() {
            let count = run.count.min(KEYS);
            recorder.write(run.first, Line::Keys { count, to: run.to });
        }
    }

    fn sent(&mut self, recorder: &Recorder, agent: u32, at: Ms) {
        if let Some(run) = &mut self.run {
            run.to = Some((agent, run.last));
            return;
        }
        // A menu of the system sends without a touch that the app sees.
        let caused = at - self.touched <= CAUSE;
        let at = if caused { self.touched } else { at };
        recorder.write(at, Line::Sent { agent });
    }

    /// What is under `place`: the inner one of the marks the last frame drew.
    fn hit(&self, place: Point<Pixels>, window: &Window) -> (&'static str, Option<u32>) {
        let hit = |mark: &&Mark| mark.at.is_hovered_at(place, window);
        let mut hits = self.marks.iter().rev().filter(hit);
        let Some(inner) = hits.next() else {
            return (places::ELSEWHERE, None);
        };
        // A control inside a row belongs to the row's agent.
        let agent = inner.agent.as_ref();
        let agent = agent.or_else(|| hits.find_map(|mark| mark.agent.as_ref()));
        let number = agent.and_then(|id| number(&here(), id));
        (inner.on, number.map(|(number, _)| number))
    }

    fn comes_down(&mut self, place: Point<Pixels>, window: &Window) {
        let (on, agent) = self.hit(place, window);
        self.finger = Some(Finger {
            at: now(),
            place,
            on,
            agent,
        });
    }

    fn touched(
        &mut self,
        recorder: &Recorder,
        touch: Touch,
        place: Point<Pixels>,
        window: &Window,
    ) {
        // A finger that was cancelled is not this one.
        let near = |finger: &Finger| (finger.place - place).magnitude() <= f64::from(3. * TAP);
        if !self.finger.as_ref().is_some_and(near) {
            self.comes_down(place, window);
        }
        let Some(finger) = self.finger.take() else {
            return;
        };
        self.touched = finger.at;
        if finger.on == places::KEYS && touch == Touch::Tap {
            self.key(recorder, finger.at);
            return;
        }
        self.end_run(recorder);
        let scale = crate::text_scale::content_scale(window);
        let points = |length: Pixels| (f32::from(length) * scale).round() as i32;
        recorder.write(
            finger.at,
            Line::Touch {
                touch,
                x: points(finger.place.x),
                y: points(finger.place.y),
                on: finger.on,
                agent: finger.agent,
            },
        );
    }
}

fn touched(touch: Touch, place: Point<Pixels>, window: &Window) {
    HAND.with_borrow_mut(|hand| hand.touched(&here(), touch, place, window));
}

/// A tap, or a pan, by how far the finger came.
fn by_way(from: Point<Pixels>, to: Point<Pixels>) -> Touch {
    let far = (to - from).magnitude() > f64::from(TAP);
    if far { Touch::Scroll } else { Touch::Tap }
}

/// Listens to every touch of the window before anything else does, and
/// forgets the marks of the frame before. It is the first child of the root.
pub(super) fn listener() -> AnyElement {
    canvas(
        |_, _, _| HAND.with_borrow_mut(|hand| hand.marks.clear()),
        |_, (), window, _| {
            let first = |phase| phase == DispatchPhase::Capture;
            window.on_mouse_event(move |event: &TouchDragEvent, phase, window, _| {
                if !first(phase) {
                    return;
                }
                match event.phase {
                    TouchPhase::Started => {
                        HAND.with_borrow_mut(|hand| hand.comes_down(event.start_position, window))
                    }
                    TouchPhase::Ended => {
                        let touch = by_way(event.start_position, event.position);
                        touched(touch, event.start_position, window);
                    }
                    _ => {}
                }
            });
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, _| {
                if first(phase) && event.phase == TouchPhase::Ended {
                    let touch = by_way(event.start_position, event.position);
                    touched(touch, event.start_position, window);
                }
            });
            window.on_mouse_event(move |event: &MouseDownEvent, phase, window, _| {
                if first(phase) {
                    touched(Touch::Tap, event.position, window);
                }
            });
            window.on_mouse_event(move |event: &ScrollEvent, phase, window, _| {
                if first(phase) && begins(event) {
                    touched(Touch::Scroll, event.position, window);
                }
            });
        },
    )
    .absolute()
    .size_0()
    .into_any_element()
}

/// Whether a scroll begins here. A wheel only ever says that it moved.
fn begins(event: &ScrollEvent) -> bool {
    let at = now();
    let notch = event.touch_phase == TouchPhase::Moved && !event.delta.precise();
    let begins = HAND.with_borrow(|hand| at - hand.wheel > WHEEL);
    if notch {
        HAND.with_borrow_mut(|hand| hand.wheel = at);
    }
    event.touch_phase == TouchPhase::Started || (notch && begins)
}
