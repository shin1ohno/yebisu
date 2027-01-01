//! What of a frame was on the screen: where the buttons stand, which rows of
//! the pane, and which answers could be read whole. The parts of a frame
//! note it while they are painted, and the last layer hands it to the deck
//! (`ask/deck/stage.rs`).
use crate::{app::Smoke, ask::deck::Said, shell::footer::keys::KeyOwner};
use gpui::{
    AnyElement, Bounds, Context, ListState, Pixels, SharedString, Window, canvas, prelude::*, px,
};
use std::time::Instant;

/// A rounded edge is no cut.
const SLACK: Pixels = px(1.);

/// Nothing above it cuts what is drawn at `bounds`.
fn uncut(bounds: Bounds<Pixels>, window: &Window) -> bool {
    let seen = window.content_mask().bounds.intersect(&bounds).size;
    seen.width >= bounds.size.width - SLACK && seen.height >= bounds.size.height - SLACK
}

/// `text`, as the element around the caller draws it, needs no more than
/// `lines` lines of `width`.
fn fits(text: &str, lines: usize, width: Pixels, window: &Window) -> bool {
    let style = window.text_style();
    let size = style.font_size.to_pixels(window.rem_size());
    let wrap = (lines > 1).then_some(width + SLACK);
    let run = style.to_run(text.len());
    let text = SharedString::from(text.to_owned());
    let shaped = window
        .text_system()
        .shape_text(text, size, &[run], wrap, None);
    shaped.is_ok_and(|shaped| {
        let needed = shaped.iter().map(|line| line.wrap_boundaries().len() + 1);
        needed.sum::<usize>() <= lines
            && (lines > 1 || shaped.iter().all(|line| line.width() <= width + SLACK))
    })
}

impl Smoke {
    /// A layer over a text that is drawn in at most `lines` lines: it notes
    /// that `part` is on the screen when nothing of the text is cut.
    pub(super) fn deck_said(
        &self,
        part: Said,
        text: &str,
        lines: usize,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let entity = cx.entity();
        let text = text.to_owned();
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                if uncut(bounds, window) && fits(&text, lines, bounds.size.width, window) {
                    entity.update(cx, |this, _| {
                        if let Some(visit) = &mut this.shell.deck.visit {
                            visit.sight.parts.insert(part);
                        }
                    });
                }
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// A layer over the decision: it notes where that stands. When it stands
    /// elsewhere, a finger on its way finds another button.
    pub(super) fn watch_deck_decision(&self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |bounds, (), _, cx| {
                entity.update(cx, |this, _| {
                    if let Some(visit) = &mut this.shell.deck.visit {
                        let (at, size) = (bounds.origin, bounds.size);
                        let whole = |length: Pixels| f32::from(length).round() as i32;
                        visit.sight.area = [at.x, at.y, size.width, size.height].map(whole);
                    }
                });
            },
        )
        .absolute()
        .inset_0()
        .into_any_element()
    }

    /// The last layer of a frame: everything above was painted.
    pub(super) fn watch_deck_paint(&self, cx: &mut Context<Self>) -> AnyElement {
        let entity = cx.entity();
        canvas(
            |_, _, _| (),
            move |_, (), window, cx| {
                entity.update(cx, |this, cx| {
                    if this.note_deck_paint() {
                        // Asked for inside a draw, it would be lost.
                        cx.defer_in(window, |_, _, cx| cx.notify());
                    }
                });
            },
        )
        .absolute()
        .size_0()
        .into_any_element()
    }

    fn note_deck_paint(&mut self) -> bool {
        // Nobody sees what is painted under a sheet, also one of the system's,
        // or in the place of the card while a terminal is opened.
        let covered = self.key_owner() != KeyOwner::AnswerDeck
            || self.deck_is_leaving()
            || self.shell.deck.away;
        let now = Instant::now();
        let deck = &mut self.shell.deck;
        let Some(visit) = &mut deck.visit else {
            return false;
        };
        let mut sight = std::mem::take(&mut visit.sight);
        if covered {
            deck.deck.covered(now);
            return false;
        }
        let spelled = deck
            .deck
            .armed(now)
            .is_some_and(|armed| !armed.rows().is_empty());
        if visit.aside.is_none() || spelled {
            sight.rows = rows_in_sight(&visit.rows, visit.rows.item_count());
        }
        deck.deck.painted(now, sight)
    }
}

/// The rows of `list` whose top or bottom edge is in its viewport.
fn rows_in_sight(list: &ListState, count: usize) -> Vec<(usize, bool, bool)> {
    let view = list.viewport_bounds();
    let mut rows = Vec::new();
    for index in list.logical_scroll_top().item_ix..count {
        let Some(row) = list.bounds_for_item(index) else {
            break;
        };
        if row.top() >= view.bottom() {
            break;
        }
        let within = |edge| edge >= view.top() - SLACK && edge <= view.bottom() + SLACK;
        rows.push((index, within(row.top()), within(row.bottom())));
    }
    rows
}
