//! Turns the last view that may be shown into cells over the confirmed
//! screen.

use super::{Editor, lay::Laid, look::partner_place, resolve::same_symbol, view::Mode};
use crate::{Key, Overlay, OverlayCell, Style, grid::Grid, line::Line};

impl Editor {
    pub(super) fn draw(&mut self, grid: &Grid) {
        self.overlay = None;
        if self.on.is_none() || self.missed.is_some() {
            return;
        }
        if !self.vouched() {
            return self.hide();
        }
        let away = |base: &super::View| {
            base.mode.types()
                && grid.caret.zip(self.area).is_some_and(|(caret, area)| {
                    !area.contains(caret.x, caret.y) && caret.y != area.bottom
                })
        };
        if self.base.as_ref().is_some_and(away) {
            return;
        }
        let Some(habits) = self.habits() else { return };
        // Up to the last view that is known: what a command did to the text
        // may be unknown while the next one is typed on its own row. A key's
        // text appears as a whole.
        let trusted = self
            .pending
            .iter()
            .take_while(|sent| sent.acts.iter().all(|act| habits.trusted(*act)));
        let count = trusted
            .enumerate()
            .filter(|(_, sent)| sent.whole && sent.view.clear() && sent.number > self.outdated)
            .last()
            .map_or(0, |(index, _)| index + 1);
        // An `O` right behind an escape shows as a letter for a moment.
        let last = count
            .checked_sub(1)
            .filter(|last| last + 1 == self.pending.len());
        let count = match last {
            Some(last) if self.begins_sequence(last) => last,
            _ => count,
        };
        for sent in self.pending.iter_mut().take(count) {
            sent.drawn = sent.view.clear();
        }
        let (Some(last), Some(base)) = (count.checked_sub(1), &self.base) else {
            return;
        };
        let Some(view) = self.pending.get(last).map(|sent| &sent.view) else {
            return;
        };
        let Some(habits) = self.habits() else { return };
        let laid = |view: &super::View| {
            view.page
                .as_ref()
                .filter(|page| page.sure())
                .and_then(|page| self.laid(habits, page))
        };
        let mut overlay = Overlay::default();
        let after = laid(view);
        if let Some(after) = &after {
            // What a pattern being typed moved is the server's alone.
            if let Some(before) = laid(base) {
                page_cells(&mut overlay, &before, after, grid);
            }
        }
        overlay.caret = match (&view.entry, view.mode) {
            (Some(entry), Mode::Entry(_)) => {
                let y = self.entry_row(grid);
                Some(entry_cells(&mut overlay, entry, y, grid))
            }
            _ => after.map(|after| {
                let typed = self.pending.get(last).map(|sent| &sent.key);
                let glances = habits.glances
                    && view.mode == Mode::Insert
                    && matches!(typed, Some(Key::Text(text)) if matches!(text.as_str(), ")" | "]" | "}"));
                view.page
                    .as_ref()
                    .filter(|_| glances)
                    .and_then(|page| after.place(page, partner_place(page)?))
                    .unwrap_or(after.caret)
            }),
        };
        self.overlay = Some(overlay);
    }

    /// The row on which commands are typed.
    fn entry_row(&self, grid: &Grid) -> u16 {
        let typing = self
            .base
            .as_ref()
            .is_some_and(|base| matches!(base.mode, Mode::Entry(_)));
        match grid.caret {
            Some(caret) if typing => caret.y,
            _ => grid.rows.saturating_sub(1),
        }
    }
}

fn page_cells(overlay: &mut Overlay, before: &Laid, after: &Laid, grid: &Grid) {
    let area = after.area;
    for y in area.top..area.bottom {
        let rows = after.row(y).iter().zip(before.row(y));
        for ((now, was), x) in rows.zip(area.left..) {
            let Some(now) = now.as_ref().filter(|spot| spot.width > 0) else {
                continue;
            };
            let kept = was
                .as_ref()
                .is_some_and(|was| was.sym == now.sym && was.width == now.width)
                && was.as_ref().is_some_and(|was| now.loose || !was.loose);
            if kept && !now.guess {
                continue;
            }
            let shown = grid.slot(x, y).is_some_and(|slot| {
                !slot.spacer && same_symbol(slot.sym.as_str(), now.sym.as_str())
            });
            if shown && !now.guess {
                continue;
            }
            overlay.cells.push(OverlayCell {
                x,
                y,
                symbol: now.sym.as_str().to_owned(),
                style: now.style,
                width: now.width,
                unconfirmed: now.guess,
            });
        }
    }
}

/// Draws the row for commands and returns the caret's place.
fn entry_cells(overlay: &mut Overlay, entry: &Line, y: u16, grid: &Grid) -> (u16, u16) {
    let mut x = 0;
    let mut caret = None;
    let mut put = |x: u16, symbol: &str, style: Style, width: u8, unconfirmed: bool| {
        let shown = grid
            .slot(x, y)
            .is_some_and(|slot| !slot.spacer && same_symbol(slot.sym.as_str(), symbol));
        if !shown || unconfirmed {
            overlay.cells.push(OverlayCell {
                x,
                y,
                symbol: symbol.to_owned(),
                style,
                width,
                unconfirmed,
            });
        }
    };
    for (index, glyph) in entry.glyphs.iter().enumerate() {
        if index == entry.caret {
            caret = Some(x);
        }
        put(x, glyph.sym.as_str(), glyph.style, glyph.width, glyph.guess);
        x += u16::from(glyph.width);
    }
    let end = x;
    for x in end..grid.cols {
        put(x, " ", Style::default(), 1, false);
    }
    (caret.unwrap_or(end), y)
}
