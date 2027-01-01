//! Touches and mouse buttons from their beginning to their end, whatever
//! takes them on the way. The listener stands at the app's root and listens
//! while the deck is closed too, so a press counts on the deck only if all
//! of it was on the deck, and one that began there reaches nothing below it
//! after the deck closed.
//!
//! GPUI says that a touch begins (`TouchDragEvent`) and lets an element
//! claim it. One that nobody claimed becomes a click when it ends, at the
//! place and among the buttons of that moment. The deck's buttons claim
//! theirs, so such a click is never a press of theirs. A touch that the
//! system takes away before anybody claimed it ends without a word: then the
//! next click of a mouse is taken for its click, once.
use crate::{app::Smoke, ask::deck::press::GUARD};
use gpui::{
    AnyElement, App, Context, DispatchPhase, IntoElement as _, LongPressEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollDelta, ScrollEvent, ScrollSource,
    Styled as _, TouchDragEvent, TouchPhase, Window, canvas,
};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(crate) struct Sequence {
    /// A touch began, and nothing said yet what it is.
    pending: bool,
    /// The last touch went on as a pan, which coasts after its end.
    pan: bool,
    /// A mouse button is down.
    button: bool,
    /// The touch, or the button, began on the deck that is closed now.
    touch_muffled: bool,
    button_muffled: bool,
    /// A scroll of a trackpad or wheel runs, its coast included, and when it
    /// last moved.
    wheel: bool,
    wheel_at: Option<Instant>,
    wheel_muffled: bool,
    /// When the deck was closed. What begins right after that was meant for
    /// the deck: the second tap of two on Close.
    closed_at: Option<Instant>,
}

/// A wheel without a phase of its own rests this long between two turns.
const WHEEL_REST: Duration = Duration::from_millis(200);

/// What the listener heard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heard {
    TouchBegan,
    /// It rests, and is offered as a long press.
    Held,
    /// A claimed touch moves or ends, or a held one does.
    Touch,
    Pan,
    Down,
    Move,
    Up,
    /// A trackpad or a wheel: its first step, a later one or its last.
    Wheel(TouchPhase),
    /// A notch of a wheel, which tells no beginning.
    Notch,
}

impl Sequence {
    /// Takes `heard` in; true when it belongs to what began on a deck that is
    /// closed, and nothing may get it.
    fn hear(&mut self, heard: Heard, now: Instant) -> bool {
        match heard {
            Heard::TouchBegan => {
                self.pending = true;
                self.pan = false;
                self.touch_muffled = self.just_closed(now);
                self.touch_muffled
            }
            Heard::Held => self.touch_muffled,
            Heard::Touch => {
                self.pending = false;
                self.touch_muffled
            }
            Heard::Pan => {
                self.pending = false;
                self.pan = true;
                self.touch_muffled
            }
            // The click of a touch: its end comes right after it.
            Heard::Down if self.pending => self.touch_muffled,
            Heard::Down => {
                self.button = true;
                self.button_muffled = self.just_closed(now);
                self.button_muffled
            }
            Heard::Move => self.button && self.button_muffled,
            Heard::Up if self.pending => {
                self.pending = false;
                self.touch_muffled
            }
            Heard::Up => {
                self.button = false;
                std::mem::take(&mut self.button_muffled)
            }
            Heard::Wheel(phase) => {
                if phase == TouchPhase::Started {
                    self.wheel_muffled = self.just_closed(now);
                }
                self.wheel = !matches!(phase, TouchPhase::Ended | TouchPhase::Cancelled);
                let muffled = self.wheel_muffled;
                self.wheel_muffled &= self.wheel;
                muffled
            }
            Heard::Notch => {
                let before = self.wheel_at.replace(now);
                let turns = |at| now.saturating_duration_since(at) < WHEEL_REST;
                self.wheel_muffled &= before.is_some_and(turns);
                self.wheel_muffled |= self.just_closed(now);
                self.wheel_muffled
            }
        }
    }

    fn just_closed(&self, now: Instant) -> bool {
        let closed = self.closed_at;
        closed.is_some_and(|at| now.saturating_duration_since(at) < GUARD)
    }

    /// The next click is a touch that no button of the deck claimed.
    pub(super) fn is_touch(&self) -> bool {
        self.pending
    }

    /// The deck closes: `claimed` when one of its buttons holds a touch.
    pub(super) fn muffle(&mut self, claimed: bool, now: Instant) {
        self.touch_muffled = self.pending || self.pan || claimed;
        self.button_muffled = self.button;
        self.wheel_muffled = self.wheel || self.wheel_at.is_some();
        self.closed_at = Some(now);
    }

    /// It is open again: what begins now is for it.
    pub(super) fn opened(&mut self) {
        self.closed_at = None;
    }
}

impl Smoke {
    /// Takes `heard` in, and ends it here when nothing may get it.
    fn hear_deck(&mut self, heard: Heard, window: &mut Window, cx: &mut Context<Self>) {
        let deck = &mut self.shell.deck;
        let muffled = deck.sequence.hear(heard, super::clock::now());
        if matches!(heard, Heard::TouchBegan | Heard::Down)
            && let Some(visit) = &mut deck.visit
        {
            // A press that begins anywhere ends the one before it.
            visit.down = None;
        }
        if muffled {
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    /// The listener; the last child of the app's root.
    pub(crate) fn watch_sequences(&self, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity().downgrade();
        let hear = move |heard, window: &mut Window, cx: &mut App| {
            let _ = owner.update(cx, |this, cx| this.hear_deck(heard, window, cx));
        };
        canvas(
            |_, _, _| (),
            move |_, (), window, _| {
                let capture = |phase| phase == DispatchPhase::Capture;
                let on = hear.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if capture(phase) {
                        let began = event.phase == TouchPhase::Started;
                        let heard = if began {
                            Heard::TouchBegan
                        } else {
                            Heard::Touch
                        };
                        on(heard, window, cx);
                    }
                });
                let on = hear.clone();
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    if capture(phase) {
                        // One that nobody claims is a tap after all.
                        let held = event.phase == TouchPhase::Started;
                        let heard = if held { Heard::Held } else { Heard::Touch };
                        on(heard, window, cx);
                    }
                });
                let on = hear.clone();
                window.on_mouse_event(move |event: &ScrollEvent, phase, window, cx| {
                    if capture(phase) {
                        let heard = match (event.source, event.delta) {
                            (ScrollSource::Touch, _) => Heard::Pan,
                            (_, ScrollDelta::Lines(_)) => Heard::Notch,
                            _ => Heard::Wheel(event.touch_phase),
                        };
                        on(heard, window, cx);
                    }
                });
                let on = hear.clone();
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if capture(phase) && event.button == MouseButton::Left {
                        on(Heard::Down, window, cx);
                    }
                });
                let on = hear.clone();
                window.on_mouse_event(move |_: &MouseMoveEvent, phase, window, cx| {
                    if capture(phase) {
                        on(Heard::Move, window, cx);
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if capture(phase) && event.button == MouseButton::Left {
                        hear(Heard::Up, window, cx);
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }
}

#[cfg(test)]
#[path = "sequence_tests.rs"]
mod tests;
