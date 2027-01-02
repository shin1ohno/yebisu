//! Presses on the deck. The deck's buttons claim a touch when it starts and
//! keep what was on the screen at that moment; lifting counts only on the
//! same button and in the same generation (`ask/deck/stage.rs`). A mouse
//! button does the same. A touch that no button claimed is none of them when
//! it ends (`sequence.rs`).
//!
//! Everything in the decision area claims its touches, the space between the
//! buttons too: a finger that rests there presses nothing when it lifts.
use crate::{
    app::Smoke,
    ask::deck::{
        Note,
        press::{Ignored, Press},
    },
    ask::{journal, now_ms},
};
use gpui::{
    AnyElement, Context, DispatchPhase, HitboxBehavior, IntoElement as _, MouseButton,
    MouseDownEvent, MouseUpEvent, TouchDragEvent, TouchPhase, Window, canvas, prelude::*,
};

/// What can stand in the place of the evidence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Aside {
    /// The recommendation's whole reason.
    Reason,
    /// What the deck cannot see.
    Gaps,
    /// What the terminal says beside its question, and where the call
    /// reaches.
    Alerts,
}

/// How far a finger may move and still press.
const SLOP: f32 = 24.;

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Tap {
    /// An answer, or a step towards one.
    Press(Press),
    Reply,
    LeaveField,
    /// Closes the deck; the one press that needs no pause.
    Close,
    Terminal,
    Dismiss,
    TakeBack,
    Next,
    Later,
    Back,
    Undo,
    ShowAsk(usize),
    /// The next page of the choices.
    MoreChoices,
    /// The whole reason, or the evidence again.
    Reason,
    /// What the deck cannot see, or the evidence again.
    Gaps,
    /// Everything that stands beside the choices, or the evidence again.
    Alerts,
    /// This note was read.
    NoteRead(Note),
    /// Nothing: the space between the buttons.
    Nowhere,
}

impl Smoke {
    /// The layer that makes its parent a button for `tap`.
    pub(super) fn deck_tap(&self, tap: Tap, cx: &mut Context<Self>) -> AnyElement {
        let owner = cx.entity().downgrade();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |_, hitbox, window, _| {
                let (touched, clicked) = (hitbox.clone(), hitbox.clone());
                let (for_touch, for_click) = (owner.clone(), owner.clone());
                let (touch_tap, click_tap) = (tap.clone(), tap.clone());
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble
                        || !touched.is_hovered_at(event.start_position, window)
                        || window.default_prevented()
                    {
                        return;
                    }
                    window.prevent_default();
                    cx.stop_propagation();
                    let moved = event.position - event.start_position;
                    let near = f32::from(moved.x).abs() <= SLOP && f32::from(moved.y).abs() <= SLOP;
                    let _ = for_touch.update(cx, |this, cx| match event.phase {
                        TouchPhase::Started => this.deck_down(touch_tap.clone(), cx),
                        TouchPhase::Ended => this.deck_up(&touch_tap, near, window, cx),
                        TouchPhase::Moved => {}
                        _ => this.deck_up(&touch_tap, false, window, cx),
                    });
                });
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && clicked.is_hovered(window)
                        && !window.default_prevented()
                    {
                        window.prevent_default();
                        cx.stop_propagation();
                        let _ = for_click.update(cx, |this, cx| {
                            if !this.shell.deck.sequence.is_touch() {
                                this.deck_down(click_tap.clone(), cx);
                            }
                        });
                    }
                });
                window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                    if phase == DispatchPhase::Bubble
                        && event.button == MouseButton::Left
                        && hitbox.is_hovered(window)
                    {
                        cx.stop_propagation();
                        let _ = owner.update(cx, |this, cx| this.deck_up(&tap, true, window, cx));
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    pub(super) fn deck_down(&mut self, tap: Tap, cx: &mut Context<Self>) {
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.note_deck_down("touch", &super::qa::tapped(&tap));
        if self.deck_is_leaving() && tap != Tap::Close {
            if let Tap::Press(press) = &tap {
                self.shell.deck.deck.lose(Some(press));
            }
            return;
        }
        self.take_deck_words(cx);
        if let Tap::Press(press) = &tap
            && self.drop_unread_press(Some(press), cx)
        {
            return;
        }
        let now = super::clock::now();
        let deck = &mut self.shell.deck.deck;
        let generation = deck.ready(now);
        let down = match &tap {
            Tap::Press(press) => deck.down(press.clone(), now).map(Some),
            Tap::Close | Tap::Nowhere => Ok(None),
            _ if generation.is_none() => Err(Ignored::TooSoon),
            _ => Ok(None),
        };
        let down = match down {
            Err(ignored) => return self.ignore_deck_press(ignored, cx),
            Ok(down) => down,
        };
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.down = Some((tap, down, generation));
            cx.notify();
        }
    }

    pub(super) fn deck_up(
        &mut self,
        tap: &Tap,
        near: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
        self.shell.deck.qa.up(&super::qa::tapped(tap), near);
        let Some(visit) = &mut self.shell.deck.visit else {
            return;
        };
        let Some((went, down, generation)) = visit.down.take() else {
            return;
        };
        cx.notify();
        if went != *tap || !near {
            // Whether he called it off or the finger slid: it was for an
            // answer and did nothing.
            if let Tap::Press(press) = &went {
                self.shell.deck.deck.lose(Some(press));
                self.say_in_deck("answer-deck-slid", cx);
            }
            return;
        }
        if let Some(down) = down {
            return self.release_deck_press(&down, false, window, cx);
        }
        // Something else came under the finger: its button was not pressed.
        let now = self.shell.deck.deck.ready(super::clock::now());
        match tap {
            Tap::Close | Tap::Nowhere => {}
            _ if now != generation => return self.ignore_deck_press(Ignored::Stale, cx),
            _ => {}
        }
        self.do_deck_tap(tap, window, cx);
    }

    fn do_deck_tap(&mut self, tap: &Tap, window: &mut Window, cx: &mut Context<Self>) {
        match tap {
            Tap::Press(_) | Tap::Nowhere => {}
            Tap::Close => self.close_answer_deck(window, cx),
            Tap::Reply => {
                self.open_deck_field(window, cx);
            }
            Tap::LeaveField => self.close_deck_field(window, cx),
            Tap::Terminal => self.open_deck_terminal(window, cx),
            Tap::Dismiss => self.dismiss_deck_card(cx),
            Tap::TakeBack => self.take_back_deck_answer(cx),
            Tap::Next => self.next_deck_card(cx),
            Tap::Later => self.step_deck(true, cx),
            Tap::Back => self.step_deck(false, cx),
            Tap::Undo => self.undo_deck_answer(cx),
            Tap::ShowAsk(ask) => {
                self.take_deck_words(cx);
                self.shell.deck.deck.show_ask(*ask);
            }
            Tap::MoreChoices => self.shell.deck.deck.turn_page(),
            Tap::Reason => self.read_beside(Aside::Reason),
            Tap::Gaps => self.read_beside(Aside::Gaps),
            Tap::Alerts => self.read_beside(Aside::Alerts),
            Tap::NoteRead(note) => {
                let read = self.shell.deck.deck.record_mut().note_read(note);
                if let Some(answer_id) = read {
                    let line = journal::told(&answer_id, now_ms());
                    self.deck_journal().record(line);
                }
            }
        }
        self.sync_deck_field(window, cx);
        cx.notify();
    }

    /// Shows `aside` in the place of the evidence, or the evidence again.
    fn read_beside(&mut self, aside: Aside) {
        if let Some(visit) = &mut self.shell.deck.visit {
            visit.aside = Some(aside).filter(|aside| visit.aside != Some(*aside));
        }
    }

    /// Whether a finger is down on `tap` now.
    pub(super) fn deck_is_down(&self, tap: &Tap) -> bool {
        let down = self.shell.deck.visit.as_ref();
        down.and_then(|visit| visit.down.as_ref())
            .is_some_and(|(went, _, _)| went == tap)
    }
}
