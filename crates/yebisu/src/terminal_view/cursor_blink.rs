//! The cursor's blink, off until Settings › Display turns it on. It is lit
//! while keys are typed, while it moves, and while the terminal is not where
//! keys go; a steady cursor and a view nobody looks at keep no timer.
use crate::app::Smoke;
use gpui::Context;
use sheprd_client::protocol::CursorState;
use std::time::{Duration, Instant};

/// How long the cursor stays lit, and then dark.
const HALF: Duration = Duration::from_millis(600);

#[derive(Default)]
pub(crate) struct CursorBlink {
    /// The cursor drawn last and when its blink began.
    since: Option<(CursorState, Instant)>,
    /// A redraw is due at the next change; there is never more than one.
    waking: bool,
}

/// A program that chose no cursor (0) follows the setting; an odd DECSCUSR
/// shape asks for a blink and an even one for none.
fn blinks(cursor: &CursorState) -> bool {
    cursor.visible && (cursor.shape == 0 || cursor.shape % 2 == 1)
}

impl CursorBlink {
    /// A key was pressed: the cursor is lit for a whole half again.
    pub(crate) fn restart(&mut self) {
        self.since = None;
    }

    /// Whether `cursor` is lit at `now`, and when that changes.
    fn lit(&mut self, cursor: &CursorState, now: Instant) -> (bool, Duration) {
        let since = match &self.since {
            Some((drawn, since)) if drawn == cursor => *since,
            _ => {
                self.since = Some((cursor.clone(), now));
                now
            }
        };
        let spent = now.saturating_duration_since(since).as_nanos();
        let half = HALF.as_nanos();
        let left = u64::try_from(half - spent % half).unwrap_or_default();
        ((spent / half).is_multiple_of(2), Duration::from_nanos(left))
    }
}

impl Smoke {
    /// Whether the cursor is lit in the frame drawn now. `active` is whether
    /// keys reach the terminal. Asks for the redraw of the next change.
    pub(super) fn cursor_lit(&mut self, active: bool, cx: &mut Context<Self>) -> bool {
        let cursor = self
            .terminal
            .live
            .surface
            .as_ref()
            .and_then(|surface| match &surface.popup {
                Some(popup) => popup.frame.cursor.clone(),
                None => surface.frame.cursor.clone(),
            })
            // A composition stays readable while the IME edits it.
            .filter(|_| self.terminal.input.composition.text.is_empty())
            .filter(|cursor| active && self.terminal_look.cursor_blink && blinks(cursor));
        let blink = &mut self.terminal.blink;
        let Some(cursor) = cursor else {
            blink.restart();
            return true;
        };
        let (lit, left) = blink.lit(&cursor, cx.background_executor().now());
        if !blink.waking {
            blink.waking = true;
            let wake = cx.background_executor().timer(left);
            cx.spawn(async move |weak, cx| {
                wake.await;
                let _ = weak.update(cx, |this, cx| {
                    for terminal in this.board.terminals_mut(&mut this.terminal) {
                        terminal.blink.waking = false;
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        lit
    }
}
