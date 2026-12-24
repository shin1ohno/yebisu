//! Comparing guesses with the screen, and turning a guess into cells.

use crate::{
    Key, Overlay, OverlayCell, Style,
    apply::State,
    boxed,
    engine::{Lock, sent_copies},
    field::{Field, Wrap, faint},
    grid::{Caret, CaretKind, Grid},
    line::Line,
};
use std::ops::RangeInclusive;

/// The state of `states` that the screen shows, or `None`. States are
/// compared where they differ from each other: their text, the caret, and
/// the cells any of them would leave blank.
pub(crate) fn fit(
    grid: &Grid,
    caret: Caret,
    lock: &Lock,
    states: &[&State],
    fixed: bool,
) -> Option<usize> {
    if let Wrap::Box(shape) = lock.field.wrap {
        return boxed::fit(shape, grid, caret, states);
    }
    let laid: Vec<_> = states
        .iter()
        .map(|state| lock.field.lay(&state.line, grid.rows))
        .collect();
    let reach = laid
        .iter()
        .flatten()
        .map(|laid| (laid.end.1, laid.end.0))
        .max()?;
    states.iter().zip(&laid).position(|(state, laid)| {
        let Some(laid) = laid else {
            return false;
        };
        if laid.caret.0 != caret.x {
            return false;
        }
        let shift = i32::from(caret.y) - i32::from(laid.caret.1);
        let below = i32::from(laid.end.1) + 1 - i32::from(grid.rows);
        if fixed && shift != -below.max(0) {
            return false;
        }
        let row = |y: u16| u16::try_from(i32::from(y) + shift).ok();
        let same = state
            .line
            .glyphs
            .iter()
            .zip(&laid.places)
            .all(|(glyph, &(x, y))| {
                row(y).and_then(|y| grid.slot(x, y)).is_some_and(|slot| {
                    let shown = slot.sym.as_str();
                    same_symbol(shown, glyph.sym.as_str()) || lock.folds && glyph.alike(shown)
                })
            });
        same && (laid.end.1..=reach.0).all(|y| {
            let from = if y == laid.end.1 {
                laid.end.0
            } else {
                lock.field.cont
            };
            let to = if y == reach.0 {
                reach.1
            } else {
                lock.field.right
            };
            (from..to.max(from)).all(|x| {
                row(y).is_none_or(|y| {
                    grid.blank(x, y) || grid.slot(x, y).is_some_and(|slot| faint(slot.style))
                })
            })
        })
    })
}

/// How often `line`, if something is typed on it, stands above the caret.
pub(crate) fn copies(grid: &Grid, caret: Caret, field: Field, line: &Line) -> usize {
    if let Wrap::Box(shape) = field.wrap {
        return sent_copies(grid, shape, line);
    }
    let Some(laid) = field.lay(line, grid.rows) else {
        return 0;
    };
    if line.glyphs.len() <= line.floor {
        return 0;
    }
    let tall = laid.end.1 - field.top;
    (0..caret.y.saturating_sub(tall))
        .filter(|top| {
            line.glyphs
                .iter()
                .zip(&laid.places)
                .all(|(glyph, &(x, y))| {
                    grid.slot(x, y - field.top + top)
                        .is_some_and(|slot| same_symbol(slot.sym.as_str(), glyph.sym.as_str()))
                })
        })
        .count()
}

fn same_symbol(shown: &str, guessed: &str) -> bool {
    shown == guessed || (shown.trim().is_empty() && guessed.trim().is_empty())
}

/// `state` as the screen has it: the server's own styles, nothing guessed.
pub(crate) fn confirmed(grid: &Grid, field: Field, mut state: State) -> State {
    if let Wrap::Box(shape) = field.wrap {
        return shape.confirmed(grid, state);
    }
    if let Some(laid) = field.lay(&state.line, grid.rows) {
        for (glyph, &(x, y)) in state.line.glyphs.iter_mut().zip(&laid.places) {
            glyph.guess = false;
            if let Some(slot) = grid.slot(x, y) {
                if slot.sym != glyph.sym && glyph.alike(slot.sym.as_str()) {
                    glyph.show_as(slot.sym.as_str());
                }
                glyph.style = slot.style;
                if (x, y) == laid.caret {
                    glyph.style = under_caret(grid, slot.style);
                }
            }
        }
    }
    if let Some(caret) = grid.caret
        && let Some(found) = crate::field::find(grid, caret)
    {
        state.ghost = found.ghost;
    }
    state
}

/// The look the text under the caret has without the caret.
pub(crate) fn under_caret(grid: &Grid, style: Style) -> Style {
    let Some(Caret {
        x,
        y,
        kind: CaretKind::Drawn(look),
        ..
    }) = grid.caret
    else {
        return style;
    };
    if look.reversed() {
        return Style {
            modifier: style.modifier & !Style::REVERSED,
            ..style
        };
    }
    // Colours already swapped by the server: as the text before it.
    x.checked_sub(1)
        .and_then(|x| grid.slot(x, y))
        .map_or_else(Style::default, |slot| slot.style)
}

pub(crate) struct Echo {
    /// Pending keys the screen contains.
    pub(crate) count: usize,
    /// Characters of them that stand before the caret.
    pub(crate) glyphs: usize,
}

/// The most pending keys whose typed characters stand right before the caret
/// as an echo: put there since those keys were sent, not found there.
pub(crate) fn echoed(
    keys: &[(&Key, Option<Caret>)],
    caret: Caret,
    line: &Line,
    counts: RangeInclusive<usize>,
) -> Option<Echo> {
    counts.rev().filter(|&count| count > 0).find_map(|count| {
        let mut at = line.caret;
        let mut glyphs = 0;
        let mut index = count;
        // The typed characters before the caret, newest first.
        while let Some(before) = index.checked_sub(1)
            && let Some((Key::Text(text), _)) = keys.get(before)
        {
            for c in text.chars().rev() {
                at = at.checked_sub(1)?;
                let mut buffer = [0; 4];
                let shown = line.glyphs.get(at)?;
                if shown.sym.as_str() != &*c.encode_utf8(&mut buffer) {
                    return None;
                }
                glyphs += 1;
            }
            index = before;
        }
        // Behind a submit, only a caret on another row proves that the submit
        // was taken: `sudo` typed, then a password, must never be confirmed
        // by the late echo of the command's own letters.
        let submitted = index
            .checked_sub(1)
            .and_then(|before| keys.get(before))
            .filter(|(key, _)| crate::learn::leaves_line(key));
        let moved = match submitted {
            Some((_, sent)) => sent.is_some_and(|sent| sent.y != caret.y),
            None => keys
                .get(index)
                .and_then(|(_, sent)| *sent)
                .is_none_or(|sent| (sent.x, sent.y) != (caret.x, caret.y)),
        };
        (glyphs > 0 && moved).then_some(Echo { count, glyphs })
    })
}

/// The cells in which `state` differs from the confirmed screen.
pub(crate) fn overlay(grid: &Grid, lock: &Lock, state: &State) -> Option<Overlay> {
    if let Wrap::Box(shape) = lock.field.wrap {
        return shape.overlay(grid, lock.caret, state);
    }
    let base = lock.field.lay(&lock.base.line, grid.rows)?;
    let laid = lock.field.lay(&state.line, grid.rows)?;
    if laid.end.1.max(laid.caret.1) >= grid.rows {
        return crate::scroll::overlay(grid, lock, state, &laid);
    }
    let mut cells = Vec::new();
    let look = match lock.caret.kind {
        CaretKind::Drawn(look) => Some(look),
        CaretKind::Hardware => None,
    };
    let mut put = |x: u16, y: u16, symbol: &str, style: Style, width: u8, unconfirmed: bool| {
        let same = grid.slot(x, y).is_some_and(|slot| {
            same_symbol(slot.sym.as_str(), symbol) && slot.style == style && !slot.spacer
        });
        if !same || unconfirmed {
            cells.push(OverlayCell {
                x,
                y,
                symbol: symbol.to_owned(),
                style,
                width,
                unconfirmed,
            });
        }
    };
    let caret_style = |mut style: Style, at: (u16, u16)| {
        if at == laid.caret
            && let Some(look) = look
        {
            if look.reversed() {
                style.modifier |= Style::REVERSED;
            } else {
                style = look;
            }
        }
        style
    };
    for (glyph, &(x, y)) in state.line.glyphs.iter().zip(&laid.places) {
        let style = caret_style(glyph.style, (x, y));
        let symbol = glyph.sym.as_str();
        put(x, y, symbol, style, glyph.width, glyph.guess);
    }
    let marks = lock.field.marks(&laid, &state.line);
    for &(x, y) in &marks {
        put(x, y, "\\", Style::default(), 1, false);
    }
    for (x, y) in lock.field.marks(&base, &lock.base.line) {
        if !marks.contains(&(x, y)) {
            put(x, y, " ", Style::default(), 1, false);
        }
    }
    // The suggestion that is left, then blanks over what stood there before.
    let (mut x, y) = laid.end;
    for glyph in &state.ghost {
        if x + u16::from(glyph.width) > lock.field.right {
            break;
        }
        put(
            x,
            y,
            glyph.sym.as_str(),
            caret_style(glyph.style, (x, y)),
            glyph.width,
            false,
        );
        x += u16::from(glyph.width);
    }
    if look.is_some() && laid.caret == laid.end && state.ghost.is_empty() {
        put(x, y, " ", caret_style(Style::default(), (x, y)), 1, false);
        x += 1;
    }
    let ghost: u16 = lock
        .base
        .ghost
        .iter()
        .map(|glyph| u16::from(glyph.width))
        .sum();
    let old = (
        base.end.1,
        base.end
            .0
            .saturating_add(ghost.max(1))
            .min(lock.field.right),
    );
    for row in y..=old.0.max(y) {
        let from = if row == y { x } else { lock.field.cont };
        let to = if row == old.0 {
            old.1
        } else {
            lock.field.right
        };
        if row > old.0 {
            break;
        }
        for x in from..to {
            let caret = look.is_some() && (x, row) == (lock.caret.x, lock.caret.y);
            if caret || !grid.blank(x, row) {
                let mut style = grid.slot(x, row).map(|slot| slot.style).unwrap_or_default();
                if caret {
                    style = under_caret(grid, style);
                }
                style.modifier = 0;
                put(x, row, " ", style, 1, false);
            }
        }
    }
    Some(Overlay {
        cells,
        caret: Some(laid.caret),
    })
}
