//! The one rule for every question that a host puts to the person: links, the
//! clipboard, files (`remote_scene/notice.rs`), approving code and removing it
//! (`gallery/card.rs`).
//!
//! The host sees the keys and fingers that reach it and chooses the moment of its
//! question, so a person who types or taps could say yes without having read
//! anything. Therefore:
//!
//! - A question never comes up while a finger or a button is down.
//! - It can be read from the first picture that shows it with nothing above it.
//!   Until it could be read for [`CALM`] without a press or a key, nothing answers
//!   it: who goes on typing or tapping has not looked up yet.
//! - A press that began before that answers nothing, however late it ends, and
//!   neither does a key that is held.
//! - Only a press on its button says yes. Return and Escape say no: who types a
//!   line does not look at what has come up meanwhile.
//! - After the app was away every question is read anew, wherever it is asked
//!   ([`returned`]): something of the system may have been above it.
use gpui::{
    App, Context, DispatchPhase, Entity, Global, IntoElement, KeyDownEvent, LongPressEvent,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ScrollEvent, ScrollSource, Styled as _, Task,
    TouchDragEvent, TouchPhase, Window, canvas,
};
use std::time::{Duration, Instant};

/// How long a question is read before anything answers it.
pub(crate) const CALM: Duration = Duration::from_millis(600);

/// How often the app came back to the screen.
#[derive(Default)]
struct Returns(u64);

impl Global for Returns {}

/// The app is on the screen again. All gates of the app hear of it by themselves,
/// so no view that asks can be forgotten.
pub(crate) fn returned(cx: &mut App) {
    cx.default_global::<Returns>().0 += 1;
    // A view that is not drawn again would show buttons that do not work.
    cx.refresh_windows();
}

fn returns(cx: &App) -> u64 {
    cx.try_global::<Returns>().map_or(0, |returns| returns.0)
}

/// A view that asks. It has one question at a time.
pub(crate) trait Asks: Sized + 'static {
    fn gate(&mut self) -> &mut Gate;

    /// Whether nothing of yebisu lies above its question.
    fn is_on_top(&self, window: &Window, cx: &Context<Self>) -> bool;

    /// No finger is down any more: what waits can come up.
    fn fingers_up(&mut self, window: &mut Window, cx: &mut Context<Self>);
}

/// Keeps the rule for one view.
#[derive(Debug, Default)]
pub(crate) struct Gate {
    is_down: bool,
    /// When the last press began.
    pressed: Option<Instant>,
    is_open: bool,
    readable: Option<Instant>,
    /// Draws the buttons again when they begin to work.
    wake: Option<Task<()>>,
    /// Nobody will hear the end of the last press.
    is_lost: bool,
    /// The [`Returns`] that it knows of, once it was painted.
    returns: Option<u64>,
}

impl Gate {
    /// There is a question to show. Whether it may come up now; otherwise
    /// [`Asks::fingers_up`] follows.
    pub(crate) fn open(&mut self) -> bool {
        if self.is_down {
            return false;
        }
        self.close();
        self.is_open = true;
        true
    }

    /// The question is answered, or nobody waits for an answer any more.
    pub(crate) fn close(&mut self) {
        self.is_open = false;
        self.start_over();
    }

    /// Something was above the question: it has to be read from now on.
    pub(crate) fn start_over(&mut self) {
        self.readable = None;
        self.wake = None;
    }

    pub(crate) const fn is_open(&self) -> bool {
        self.is_open
    }

    /// Whether the buttons of the question work now.
    pub(crate) fn is_calm(&self, cx: &App) -> bool {
        self.returns == Some(returns(cx)) && self.is_calm_at(cx.background_executor().now())
    }

    fn is_calm_at(&self, now: Instant) -> bool {
        self.calm_since().is_some_and(|since| now >= since)
    }

    /// Whether the press that ends now may answer.
    pub(crate) fn takes_press(&self, cx: &App) -> bool {
        self.is_calm(cx) && self.takes_press_at(cx.background_executor().now())
    }

    fn takes_press_at(&self, now: Instant) -> bool {
        let began = self.calm_since().zip(self.pressed);
        self.is_open && self.is_calm_at(now) && began.is_some_and(|(since, at)| at >= since)
    }

    /// Whether this key says no. None says yes.
    pub(crate) fn is_refused_by<V: Asks>(
        &mut self,
        event: &KeyDownEvent,
        cx: &mut Context<V>,
    ) -> bool {
        self.follow_returns(cx);
        let now = cx.background_executor().now();
        if event.is_held || self.disturb(now) {
            cx.notify();
            return false;
        }
        self.is_open && matches!(event.keystroke.key.as_str(), "enter" | "escape")
    }

    /// Somebody presses something. True if that was too early, and the time to read
    /// starts anew with the next picture.
    fn disturb(&mut self, now: Instant) -> bool {
        let is_early = self.is_open && !self.is_calm_at(now);
        if is_early {
            self.start_over();
        }
        is_early
    }

    fn calm_since(&self) -> Option<Instant> {
        self.readable.map(|since| since + CALM)
    }

    /// What was read before the app was away does not count.
    fn follow_returns(&mut self, cx: &App) {
        let returns = returns(cx);
        if self.returns.is_some_and(|known| known != returns) {
            self.start_over();
            self.lose_press();
        }
        self.returns = Some(returns);
    }

    /// The view was away, so what was down has been let go of unheard.
    pub(crate) fn lose_press(&mut self) {
        self.is_lost = self.is_down;
    }

    /// True like [`disturb`](Self::disturb).
    fn down(&mut self, now: Instant) -> bool {
        self.is_down = true;
        self.is_lost = false;
        self.pressed = Some(now);
        self.disturb(now)
    }

    /// True when a press ended.
    fn up(&mut self) -> bool {
        std::mem::take(&mut self.is_down)
    }

    /// The question was painted.
    fn painted<V: Asks>(&mut self, is_on_top: bool, cx: &Context<V>) {
        self.follow_returns(cx);
        if !self.is_open || !is_on_top {
            self.start_over();
        } else if self.readable.is_none() {
            self.readable = Some(cx.background_executor().now());
            self.wake = Some(cx.spawn(async move |weak, cx| {
                cx.background_executor().timer(CALM).await;
                let _closed = weak.update(cx, |_, cx| cx.notify());
            }));
        }
    }
}

/// What a press does, by the events that GPUI makes of it. They come before any
/// control hears them.
enum Press {
    Begins,
    Ends,
}

impl Press {
    /// GPUI says that a touch has begun with the offer to drag, or with the end
    /// of a fling that it stops.
    fn of_phase(phase: TouchPhase) -> Option<Self> {
        match phase {
            TouchPhase::Started => Some(Self::Begins),
            TouchPhase::Moved => None,
            TouchPhase::Ended | TouchPhase::Cancelled => Some(Self::Ends),
        }
    }
}

/// Listens for the rule. Put it into the view under everything else, whether
/// there is a question or not.
///
/// GPUI tells nothing of a finger that iPadOS takes back before it became a tap
/// or a scroll. A question then waits for the next finger to lift.
pub(crate) fn ear<V: Asks>(view: &Entity<V>) -> impl IntoElement {
    let view = view.clone();
    canvas(
        |_, _, _| (),
        move |_, (), window, cx| {
            listen(&view, window);
            view.update(cx, |this, cx| {
                let is_on_top = this.is_on_top(window, cx);
                let gate = this.gate();
                gate.painted(is_on_top, cx);
                if std::mem::take(&mut gate.is_lost) && gate.up() {
                    cx.defer_in(window, |this, window, cx| this.fingers_up(window, cx));
                }
            });
        },
    )
    .absolute()
}

fn listen<V: Asks>(view: &Entity<V>, window: &mut Window) {
    macro_rules! on {
        ($event:ty, $press:expr) => {{
            let view = view.downgrade();
            window.on_mouse_event(move |event: &$event, phase, window, cx| {
                if phase != DispatchPhase::Capture {
                    return;
                }
                let _closed = view.update(cx, |this, cx| {
                    let press: fn(&$event, &Gate, &Window) -> Option<Press> = $press;
                    match press(event, this.gate(), window) {
                        Some(Press::Begins) => {
                            let now = cx.background_executor().now();
                            this.gate().follow_returns(cx);
                            if this.gate().down(now) {
                                cx.notify();
                            }
                        }
                        Some(Press::Ends) if this.gate().up() => {
                            // After everybody has heard the end of it.
                            cx.defer_in(window, |this, window, cx| this.fingers_up(window, cx));
                        }
                        Some(Press::Ends) | None => {}
                    }
                });
            });
        }};
    }
    on!(TouchDragEvent, |event, _, _| Press::of_phase(event.phase));
    on!(LongPressEvent, |event, _, _| {
        Press::of_phase(event.phase).filter(|press| matches!(press, Press::Ends))
    });
    on!(ScrollEvent, |event, gate, _| {
        let press = Press::of_phase(event.touch_phase);
        // A scroll is the same press that began before it.
        let is_new = !gate.is_down || !matches!(press, Some(Press::Begins));
        press.filter(|_| is_new && event.source == ScrollSource::Touch)
    });
    // GPUI makes both of a tap once it is over, so its beginning is known.
    on!(MouseDownEvent, |_, _, window| {
        (!window.last_input_was_touch()).then_some(Press::Begins)
    });
    on!(MouseUpEvent, |_, _, _| Some(Press::Ends));
    // The end of this one was not heard.
    on!(MouseMoveEvent, |event, _, window| {
        let is_up = event.pressed_button.is_none() && !window.last_input_was_touch();
        is_up.then_some(Press::Ends)
    });
}

#[cfg(test)]
#[path = "question_tests.rs"]
mod tests;
