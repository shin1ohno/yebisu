//! The deck's hardware keys (docs/answer-deck-screen.md, section 5). They
//! act on the card, and only while the card has the keys: with the text
//! field open every key is text, and an IME that composes there keeps even
//! Return and Escape.
use super::{AnswerDeckState, TOO_SOON, words};
use crate::{
    app::Smoke,
    ask::deck::{
        Standing,
        press::{GUARD, Ignored, Press, cancel},
    },
};
use gpui::{Context, KeyDownEvent, KeyUpEvent, Window, px};
use std::time::{Duration, Instant};

/// How far one press of an arrow and of Space scrolls the card.
const LINE: f32 = 40.;
const PAGE: f32 = 0.85;
/// While the owner writes where no field is open, keys do nothing until there
/// was none for this long. The first one after that only ends it: he may
/// have stopped to think, and Return is how a text ends.
const DEAF: Duration = Duration::from_secs(2);

/// Return this long behind a number is its second step. On the next card,
/// where the number took one, it is for nobody: nobody read that one yet.
const BEHIND: Duration = Duration::from_secs(1);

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

impl AnswerDeckState {
    /// Whether Return can be for the card on the screen: a number has not
    /// just answered the one before, or a choice waits for its second step
    /// here.
    pub(super) fn return_counts(&self, now: Instant) -> bool {
        let numbered = self.visit.as_ref().and_then(|visit| visit.numbered);
        let behind = numbered.is_some_and(|at| now.saturating_duration_since(at) < BEHIND);
        !behind || self.deck.armed(now).is_some()
    }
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
            match event.keystroke.key.as_str() {
                _ if event.is_held => {}
                "escape" => self.stay_in_deck(None, cx),
                _ => self.shell.deck.deck.lose(None),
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
        if let Some(until) = visit.deaf_until
            && key != "escape"
        {
            if !event.is_held {
                self.shell.deck.deck.lose(None);
                if super::clock::now() < until {
                    self.deafen_deck();
                } else {
                    self.hear_keys_again(cx);
                    self.say_in_deck("answer-deck-keys-again", cx);
                }
            }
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
            return self.deck_digit(digit, window, cx);
        }
        let standing = self.shell.deck.deck.front().map(|front| front.standing);
        match key {
            "enter" => match standing {
                None | Some(Standing::Void(_)) => self.next_deck_card(cx),
                // It was for the card before: this one lost no press.
                Some(_) if !self.shell.deck.return_counts(super::clock::now()) => {
                    self.ignore_deck_press(Ignored::TooSoon, cx);
                }
                Some(_) => self.deck_key_press(Press::Suggested, window, cx),
            },
            "r" => {
                if !self.open_deck_field(window, cx) {
                    self.deafen_deck();
                }
            }
            "u" if self.shell.deck.deck.last_held().is_some() => self.undo_deck_answer(cx),
            "x" if self.deck_cancel().is_some() => {
                if let Some(press) = self.deck_cancel() {
                    self.deck_key_press(press, window, cx);
                }
            }
            "d" if !self.deck_asks() => self.dismiss_deck_card(cx),
            "j" => self.go_to_deck_mark(true, cx),
            "k" => self.go_to_deck_mark(false, cx),
            "right" => self.step_deck(true, cx),
            "left" => self.step_deck(false, cx),
            "tab" => self.shell.deck.deck.turn_ask(!shift),
            "escape" => {
                let visit = self.shell.deck.visit.as_ref();
                if visit.is_some_and(|visit| visit.deaf_until.is_some()) {
                    return self.hear_keys_again(cx);
                }
                let reading = self
                    .shell
                    .deck
                    .visit
                    .as_mut()
                    .is_some_and(|visit| visit.aside.take().is_some());
                let deck = &mut self.shell.deck.deck;
                if deck.disarm() || reading {
                    return;
                }
                if deck.was_unarmed() {
                    return self.say_in_deck("answer-deck-unarmed", cx);
                }
                self.close_answer_deck(window, cx);
                self.shell.deck.escaped = Some(super::clock::now());
            }
            // A letter that means nothing here is the first of a word.
            letter if letter.chars().count() == 1 => {
                self.deafen_deck();
                if let Some(visit) = &mut self.shell.deck.visit {
                    visit.hint = Some(words::text("answer-deck-typed-nowhere"));
                    visit.hint_until = None;
                }
            }
            _ => {}
        }
    }

    /// Whether a key for the terminal was meant for the deck that Escape just
    /// closed: one Escape too many would stop the agent there, and a digit
    /// answer it. Each such Escape begins the pause again. No key with
    /// Command is held back, so the deck can be opened at once.
    pub(crate) fn deck_keeps_key(&mut self, event: &KeyDownEvent) -> bool {
        let now = super::clock::now();
        let escaped = self.shell.deck.escaped;
        let soon = escaped.is_some_and(|at| now.saturating_duration_since(at) < GUARD);
        let keeps = soon && !self.input_modal() && !event.keystroke.modifiers.platform;
        if keeps && event.keystroke.key == "escape" {
            self.shell.deck.escaped = Some(now);
        }
        keeps
    }

    /// The card on the screen is a question.
    fn deck_asks(&self) -> bool {
        let item = self.shell.deck.deck.current();
        item.is_some_and(|item| item.drawn().is_some())
    }

    /// A digit that came before the screen was there for it is not pressed
    /// later, and the ones right after it were meant for what came after:
    /// none of them counts until there was a pause.
    fn deck_digit(&mut self, digit: u8, window: &mut Window, cx: &mut Context<Self>) {
        let now = super::clock::now();
        let visit = self.shell.deck.visit.as_ref();
        let hasty = visit.and_then(|visit| visit.hasty);
        let hasty = hasty.is_some_and(|at| now.saturating_duration_since(at) < GUARD);
        let answered = visit.and_then(|visit| visit.last_answer);
        let deck = &mut self.shell.deck.deck;
        let press = deck.number(digit);
        let mut soon = hasty;
        match press {
            _ if hasty => {
                deck.lose(press.as_ref());
                self.ignore_deck_press(Ignored::TooSoon, cx);
            }
            Some(press) => {
                let takes = deck.takes_tick_away(&press);
                self.deck_key_press(press, window, cx);
                let visit = self.shell.deck.visit.as_ref();
                let ignored = visit.and_then(|visit| visit.ignored);
                soon = ignored == Some(Ignored::TooSoon);
                if takes && ignored.is_none() {
                    self.shell.deck.deck.read_first();
                }
            }
            None => {
                deck.lose(None);
                self.ignore_deck_press(Ignored::Nothing, cx);
                if let Some(visit) = &mut self.shell.deck.visit {
                    visit.hint = Some(words::text("answer-deck-no-number"));
                }
            }
        }
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hasty = soon.then_some(now);
            if visit.last_answer != answered {
                visit.numbered = Some(now);
            }
        }
    }

    /// Says `id` for a moment.
    fn say_in_deck(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.hint = Some(words::text(id));
            visit.hint_until = Some(super::clock::now() + TOO_SOON);
        }
        cx.notify();
    }

    fn hear_keys_again(&mut self, cx: &mut Context<Self>) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.deaf_until = None;
        }
        self.clear_deck_hint(cx);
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
            visit.deaf_until = Some(super::clock::now() + DEAF);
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
