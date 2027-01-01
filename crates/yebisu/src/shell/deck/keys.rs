//! The deck's hardware keys (docs/answer-deck-screen.md, section 5). They
//! act on the card, and only while the card has the keys: with the text
//! field open every key is text, and an IME that composes there keeps even
//! Return and Escape.
use crate::{
    app::Smoke,
    ask::deck::{
        Standing,
        press::{Press, cancel},
    },
};
use gpui::{Context, KeyDownEvent, KeyUpEvent, Window, px};
use std::time::{Duration, Instant};

/// How far one press of an arrow and of Space scrolls the card.
const LINE: f32 = 40.;
const PAGE: f32 = 0.85;
/// After a reply key that opened no field, keys do nothing until there was
/// none for this long: the owner is writing, and looks at the keys.
const DEAF: Duration = Duration::from_secs(2);

/// The digit of a key, a full-width one too.
fn digit(key: &str) -> Option<u8> {
    let mut chars = key.chars();
    let (ch, None) = (chars.next()?, chars.next()) else {
        return None;
    };
    let ascii = match ch {
        '\u{ff11}'..='\u{ff19}' => char::from_u32(ch as u32 - 0xfee0)?,
        ch => ch,
    };
    ascii
        .to_digit(10)
        .and_then(|digit| u8::try_from(digit).ok())
        .filter(|digit| *digit > 0)
}

impl Smoke {
    /// Every key that goes down while the deck is open, whatever part of it
    /// takes the key.
    pub(super) fn note_deck_key(
        &mut self,
        event: &KeyDownEvent,
        _window: &mut Window,
        _: &mut Context<Self>,
    ) {
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.note_deck_key_down(event, _window);
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.keys.insert(event.keystroke.key.clone());
        }
    }

    pub(super) fn deck_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(visit) = &self.shell.deck.visit else {
            return;
        };
        let on_card = visit.focus.is_focused(window);
        if self.deck_is_leaving() {
            if event.keystroke.key == "escape" && !event.is_held {
                self.stay_in_deck(None, cx);
            }
            self.end_deck_key(window, cx);
            return;
        }
        // With the text field open every key is text, or its IME's.
        let typing = self.shell.deck.deck.draft().typing.is_some();
        if self.deck_composes(cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        if modifiers.platform && !modifiers.control && !modifiers.alt {
            if !matches!(key, "j" | "o" | "z") {
                return;
            }
            if !event.is_held {
                match key {
                    "j" => self.close_answer_deck(window, cx),
                    "o" => self.open_deck_terminal(window, cx),
                    _ if on_card && !typing => self.undo_deck_answer(cx),
                    _ => {}
                }
            }
            self.end_deck_key(window, cx);
            return;
        }
        if !on_card || modifiers.control || modifiers.alt || modifiers.function {
            return;
        }
        if typing {
            // The field lost the keys for a moment; the next frame gives
            // them back. Until then none is a press.
            if key == "escape" && !event.is_held {
                self.close_deck_field(window, cx);
            }
            self.end_deck_key(window, cx);
            return;
        }
        if visit.deaf_until.is_some_and(|until| Instant::now() < until) && key != "escape" {
            self.deafen_deck();
            self.end_deck_key(window, cx);
            return;
        }
        let page = f32::from(visit.rows.viewport_bounds().size.height) * PAGE;
        let scroll = match key {
            "down" => Some(LINE),
            "up" => Some(-LINE),
            "space" if modifiers.shift => Some(-page),
            "space" | "pagedown" => Some(page),
            "pageup" => Some(-page),
            _ => None,
        };
        if let Some(distance) = scroll {
            visit.rows.scroll_by(px(distance));
            self.end_deck_key(window, cx);
            return;
        }
        // One press of a key is one step: a held key does nothing more.
        if !event.is_held {
            self.fresh_deck_key(key, modifiers.shift, window, cx);
            self.sync_deck_field(window, cx);
        }
        self.end_deck_key(window, cx);
    }

    fn fresh_deck_key(
        &mut self,
        key: &str,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(digit) = digit(key) {
            match self.shell.deck.deck.number(digit) {
                Some(press) => self.deck_key_press(press, window, cx),
                None => self.ignore_deck_press(crate::ask::deck::press::Ignored::Nothing, cx),
            }
            return;
        }
        let standing = self.shell.deck.deck.front().map(|front| front.standing);
        match key {
            "enter" => match standing {
                None | Some(Standing::Void(_)) => self.next_deck_card(cx),
                Some(_) => self.deck_key_press(Press::Suggested, window, cx),
            },
            "r" => {
                if !self.open_deck_field(window, cx) {
                    self.deafen_deck();
                }
            }
            "u" => self.undo_deck_answer(cx),
            "x" => {
                if let Some(press) = self.deck_cancel() {
                    self.deck_key_press(press, window, cx);
                }
            }
            "d" => self.dismiss_deck_card(cx),
            "j" => self.go_to_deck_mark(true, cx),
            "k" => self.go_to_deck_mark(false, cx),
            "right" => self.step_deck(true, cx),
            "left" => self.step_deck(false, cx),
            "tab" => self.shell.deck.deck.turn_ask(!shift),
            "escape" => {
                if let Some(visit) = &mut self.shell.deck.visit
                    && visit
                        .deaf_until
                        .take()
                        .is_some_and(|until| Instant::now() < until)
                {
                    return self.clear_deck_hint(cx);
                }
                let reading = self
                    .shell
                    .deck
                    .visit
                    .as_mut()
                    .is_some_and(|visit| visit.aside.take().is_some());
                if !self.shell.deck.deck.disarm() && !reading {
                    self.close_answer_deck(window, cx);
                }
            }
            _ => {}
        }
    }

    pub(super) fn deck_key_up(
        &mut self,
        event: &KeyUpEvent,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.keys.remove(&event.keystroke.key);
        }
    }

    fn end_deck_key(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        window.prevent_default();
        cx.notify();
    }

    /// The owner writes where no field is open: none of it is a press.
    pub(super) fn deafen_deck(&mut self) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.deaf_until = Some(Instant::now() + DEAF);
        }
    }

    /// What answers a form with nothing.
    pub(super) fn deck_cancel(&self) -> Option<Press> {
        let card = self.shell.deck.deck.current()?.card()?;
        cancel(card).map(|choice| Press::Choice(choice.key.clone()))
    }

    /// Scrolls to the next (or previous) line that something points at.
    fn go_to_deck_mark(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(item) = self.shell.deck.deck.current() else {
            return;
        };
        let Some(card) = item.card() else {
            return;
        };
        let mut rows = card
            .evidence
            .marks
            .iter()
            .map(|mark| mark.row)
            .collect::<Vec<_>>();
        if let Some(made) = item.recommendation() {
            rows.extend(
                made.look
                    .iter()
                    .filter_map(|look| card.evidence.place(look)),
            );
        }
        rows.sort_unstable();
        rows.dedup();
        let Some(visit) = &self.shell.deck.visit else {
            return;
        };
        let top = visit.rows.logical_scroll_top().item_ix;
        let next = if forward {
            rows.iter().find(|row| **row > top)
        } else {
            rows.iter().rev().find(|row| **row < top)
        };
        if let Some(row) = next {
            visit.rows.scroll_to(gpui::ListOffset {
                item_ix: *row,
                offset_in_item: px(0.),
            });
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "keys_tests.rs"]
mod tests;
