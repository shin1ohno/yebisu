//! Predicted echo as the app uses it: the setting, the hooks into input and
//! drawing, one timer, and the counts Settings > About shows.
use super::{Unconfirmed, report::Report};
use crate::{app::Smoke, i18n::typing as words, terminal_input::Destination};
use gpui::{Context, Task};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};
use yebisu_predict::Key;

/// A press waits this long at most for the text UIKit types for it: long
/// enough to count a busy app's delay, not text of another origin.
const PRESS_TO_TEXT: Duration = Duration::from_secs(1);
/// Presses waiting for the paint that shows them.
const MAX_UNPAINTED: usize = 64;

/// App-wide state of predicted echo; each view has its own `Predictor`.
pub(crate) struct Typing {
    /// Settings > Input > "Show typing at once".
    pub(crate) at_once: bool,
    report: Report,
    counted_from: Instant,
    reset: bool,
    /// A hardware press that may still become text.
    press: Option<Instant>,
    /// When the input callback now sending began.
    callback: Option<Instant>,
    /// Shown keys no paint has had yet.
    unpainted: Vec<Instant>,
    timer: Option<(Instant, Task<()>)>,
    /// The marks and the seconds the last paint showed.
    look: (bool, Option<u64>),
    /// A clock only the test moves.
    #[cfg(test)]
    clock: Option<Instant>,
}

impl Default for Typing {
    fn default() -> Self {
        Self {
            at_once: true,
            report: Report::default(),
            counted_from: Instant::now(),
            reset: false,
            press: None,
            callback: None,
            unpainted: Vec::new(),
            timer: None,
            look: (false, None),
            #[cfg(test)]
            clock: None,
        }
    }
}

impl Typing {
    pub(crate) fn now(&self) -> Instant {
        #[cfg(test)]
        if let Some(clock) = self.clock {
            return clock;
        }
        Instant::now()
    }

    /// A key press reached the terminal's callback.
    pub(crate) fn pressed(&mut self) {
        let now = self.now();
        self.press = Some(now);
        self.callback = Some(now);
    }

    /// The key is up: it types nothing any more.
    pub(crate) fn released(&mut self) {
        self.press = None;
    }

    /// Text reached the input callback. A hardware press comes first, and the
    /// time counts from it.
    pub(crate) fn text_arrived(&mut self) {
        let now = self.now();
        let press = self
            .press
            .take()
            .filter(|press| now.saturating_duration_since(*press) < PRESS_TO_TEXT);
        self.callback = Some(press.unwrap_or(now));
    }

    /// The paint that began with these keys has ended.
    pub(crate) fn painted(&mut self) {
        let now = self.now();
        for press in self.unpainted.drain(..) {
            self.report
                .painted
                .record(now.saturating_duration_since(press));
        }
    }

    fn shown(&mut self) {
        let Some(callback) = self.callback else {
            return;
        };
        let now = self.now();
        self.report
            .ready
            .record(now.saturating_duration_since(callback));
        if self.unpainted.len() < MAX_UNPAINTED {
            self.unpainted.push(callback);
        }
    }

    /// The lines of Settings > About, and what Copy puts on the pasteboard.
    pub(crate) fn report(&self) -> String {
        let counted = self.now().saturating_duration_since(self.counted_from);
        self.report.text(self.at_once, self.reset, counted)
    }

    pub(crate) fn reset_report(&mut self) {
        self.report = Report::default();
        self.counted_from = self.now();
        self.reset = true;
        self.unpainted.clear();
    }
}

impl crate::terminal_view::TerminalView {
    /// Lets the predictor follow the frame this view draws. `blocked`: the
    /// app needs the confirmed frame as it is.
    pub(crate) fn sync_prediction(&mut self, blocked: bool, now: Instant) -> bool {
        let blocked = blocked
            || !self.open
            || self.reconnect.suspended
            || self.navigating.is_some()
            || self.input.holds_size()
            || self.presentation.offset().is_some();
        self.predict.sync(
            &self.live,
            self.link.generation,
            self.input.retirement_revision(),
            !self.core_mode,
            blocked,
            now,
        )
    }

    /// The frame to paint, and the one source of the caret, the marked text
    /// and the candidate window: the confirmed frame with the guess in it.
    pub(crate) fn drawn_surface(&mut self) -> Option<Arc<PaneSurfaceFrame>> {
        self.predict.drawn(self.live.surface.as_ref())
    }
}

impl Smoke {
    /// Nothing is guessed while a selection, a search or the setting needs
    /// the confirmed frame.
    pub(crate) fn prediction_blocked(&self) -> bool {
        !self.typing.at_once
            || self.find.is_some()
            || self.find_handoff.paused
            || self.handoff.select_mode
            || self.handoff.selection.is_some()
    }

    pub(crate) fn sync_prediction(&mut self) -> bool {
        let blocked = self.prediction_blocked();
        let changed = self.terminal.sync_prediction(blocked, self.typing.now());
        self.count_predictions();
        changed
    }

    fn count_predictions(&mut self) {
        let new = self.terminal.predict.unreported();
        self.typing.report.tally.add(&new);
    }

    /// The link accepted an input event for `destination`. Called right after
    /// the send, in the order of the sends (`flush_terminal`).
    pub(crate) fn input_sent(&mut self, destination: &Destination, key: Option<&Key>) {
        // Switched off, only the connection's commands are counted.
        let key = key.filter(|_| self.typing.at_once);
        let now = self.typing.now();
        if self.terminal.predict.sent(destination, key, now) {
            self.typing.shown();
        }
        self.count_predictions();
    }

    /// Input that does not pass `flush_terminal` was accepted: a paste a
    /// worker sent, or the wheel.
    pub(crate) fn input_bypassed(&mut self, destination: &Destination) {
        if self.typing.at_once {
            let now = self.typing.now();
            self.terminal.predict.barrier(destination, now);
            self.count_predictions();
        }
    }

    /// The status bar's sign for typing the server has not answered.
    pub(crate) fn typing_status(&self) -> Option<String> {
        let Unconfirmed { keys, waited } = self.terminal.predict.unconfirmed(self.typing.now())?;
        let seconds = ("seconds", waited.as_secs().into());
        Some(match keys {
            Some(keys) => words::with("typing-unconfirmed", &[("keys", keys.into()), seconds]),
            None => words::with("typing-unanswered", &[seconds]),
        })
    }

    fn prediction_look(&self) -> (bool, Option<u64>) {
        let now = self.typing.now();
        let waited = self.terminal.predict.unconfirmed(now);
        (
            !self.terminal.predict.marks(now).is_empty(),
            waited.map(|unconfirmed| unconfirmed.waited.as_secs()),
        )
    }

    /// The terminal was painted: closes the times of the keys it showed and
    /// asks to be woken when the picture changes without a key or a frame.
    pub(crate) fn prediction_painted(&mut self, cx: &mut Context<Self>) {
        self.typing.painted();
        self.typing.look = self.prediction_look();
        self.arm_prediction(cx);
    }

    fn arm_prediction(&mut self, cx: &mut Context<Self>) {
        let now = self.typing.now();
        let Some(delay) = self.terminal.predict.next_change(now) else {
            self.typing.timer = None;
            return;
        };
        let due = now + delay;
        if self
            .typing
            .timer
            .as_ref()
            .is_some_and(|(armed, _)| *armed <= due)
        {
            return;
        }
        let timer = cx.background_executor().timer(delay);
        let task = cx.spawn(async move |weak, cx| {
            timer.await;
            let _ = weak.update(cx, |this, cx| {
                this.typing.timer = None;
                if this.sync_prediction() || this.prediction_look() != this.typing.look {
                    cx.notify();
                } else {
                    this.arm_prediction(cx);
                }
            });
        });
        self.typing.timer = Some((due, task));
    }
}

#[cfg(test)]
#[path = "typing_tests.rs"]
mod tests;
