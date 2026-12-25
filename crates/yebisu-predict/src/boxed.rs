//! An agent's input box as it is drawn: where its text and edges go when the
//! text changes, whether a screen shows a given text in it, and the cells in
//! which a guess differs from the screen.

use crate::{
    Overlay, OverlayCell, Style,
    apply::State,
    boxfind::{self, Uncovers},
    boxkeys::Manner,
    field::{Laid, faint},
    grid::{Caret, CaretKind, Grid, Slot},
    line::{Glyph, Line},
    wrap::Rows,
};

/// Which edge of a box stays when its text gets more or fewer rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Grows {
    /// The box stands on the bottom of the screen: its top moves.
    Up,
    /// There is room under the box: its bottom moves, and what is under it.
    Down,
    /// Not known: a text of another number of rows has no predicted place.
    Unknown,
}

/// How the rows around the text look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Edge {
    /// Rules above and below (Claude Code).
    Rule,
    /// Blank rows above and below, shaded where colours allow (Codex).
    Band,
    /// A frame with sides (Claude Code 1).
    Frame,
}

/// A box on the confirmed screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Shape {
    pub(crate) manner: Manner,
    pub(crate) edge: Edge,
    pub(crate) grows: Grows,
    /// The first row of the text, and how many rows it has.
    pub(crate) top: u16,
    pub(crate) rows: u16,
    /// The first column of the text on every row.
    pub(crate) left: u16,
    /// The last row that moves when the box grows down.
    pub(crate) last: u16,
}

impl Shape {
    /// The first text row once the text has `count` rows, if that is known.
    fn top_for(&self, count: u16, screen: u16) -> Option<u16> {
        let more = i32::from(count) - i32::from(self.rows);
        // Past this height a box starts to scroll (Claude Code: half the
        // screen less five rows; Codex: later).
        let tall = more > 0 && count > (screen / 2).saturating_sub(5);
        match self.grows {
            _ if more == 0 => Some(self.top),
            Grows::Up if !tall => {
                let top = i32::from(self.top) - more;
                u16::try_from(top).ok().filter(|&top| top > 0)
            }
            Grows::Down if i32::from(self.last) + more < i32::from(screen) => Some(self.top),
            _ => None,
        }
    }

    /// The column of the mark before the text.
    pub(crate) fn mark(&self) -> u16 {
        self.left.saturating_sub(2)
    }

    /// The mode that the mark on row `y` tells, if it is not the usual one.
    pub(crate) fn mode(&self, grid: &Grid, y: u16) -> Option<char> {
        let mark = grid.slot(self.mark(), y)?.sym.as_str().chars().next()?;
        matches!(mark, '!' | '#' | '&').then_some(mark)
    }

    fn rows_of(&self, line: &Line) -> Option<Rows> {
        self.manner.rows(&line.glyphs)
    }

    /// As `Field::lay`: glyphs that are not drawn stand where the caret
    /// before them does.
    pub(crate) fn lay(&self, line: &Line, screen: u16) -> Option<Laid> {
        let rows = self.rows_of(line)?;
        let top = self.top_for(rows.count, screen)?;
        let on = |&(x, y): &(u16, u16)| (self.left + x, top + y);
        let mut places: Vec<_> = rows.carets.iter().map(on).collect();
        let end = places.pop()?;
        let caret = rows.carets.get(line.caret).map(on)?;
        Some(Laid { places, caret, end })
    }

    /// Whether the screen shows `line` in this box, wherever the box is now.
    fn shows(&self, grid: &Grid, caret: Caret, line: &Line) -> bool {
        let Some(rows) = self.rows_of(line) else {
            return false;
        };
        let Some(&(x, y)) = rows.carets.get(line.caret) else {
            return false;
        };
        let Some(top) = caret.y.checked_sub(y) else {
            return false;
        };
        caret.x == self.left + x
            && self.mode(grid, top) == line.mode
            && self.edged(grid, top, rows.count)
            && self.filled(grid, top, &rows, line)
    }

    /// The box's own marks stand around `count` rows of text from `top`.
    fn edged(&self, grid: &Grid, top: u16, count: u16) -> bool {
        let below = top + count;
        let Some(above) = top.checked_sub(1) else {
            return false;
        };
        // The mark before the text, and nothing before its other rows.
        let marked = (0..self.left).any(|x| marks(grid, x, top));
        let bare = (top + 1..below).all(|y| !(0..self.left).any(|x| marks(grid, x, y)));
        marked
            && bare
            && match self.edge {
                Edge::Rule => is_rule(grid, above) && is_rule(grid, below),
                Edge::Band => grid.row_text(above).is_empty() && grid.row_text(below).is_empty(),
                Edge::Frame => framed(grid, above, '╭') && framed(grid, below, '╰'),
            }
    }

    /// `line` with its caret at `at`, if this box on the confirmed screen
    /// has just this text in it.
    pub(crate) fn holds(&self, grid: &Grid, line: &Line, at: (u16, u16)) -> Option<Line> {
        let rows = self.rows_of(line)?;
        let same = rows.count == self.rows
            && self.mode(grid, self.top) == line.mode
            && self.filled(grid, self.top, &rows, line);
        let caret = rows.carets.iter().rposition(|&place| place == at)?;
        same.then(|| Line {
            caret,
            goal: None,
            killed: false,
            ..line.clone()
        })
    }

    fn filled(&self, grid: &Grid, top: u16, rows: &Rows, line: &Line) -> bool {
        let wide = usize::from(self.manner.width) + 1;
        let mut cells: Vec<&str> = vec![""; wide * usize::from(rows.count)];
        for (glyph, place) in line.glyphs.iter().zip(&rows.glyphs) {
            if let Some((x, y)) = *place
                && let Some(cell) = cells.get_mut(usize::from(y) * wide + usize::from(x))
            {
                *cell = glyph.sym.as_str();
            }
        }
        cells.iter().enumerate().all(|(at, &symbol)| {
            let x = u16::try_from(at % wide).unwrap_or(0);
            let y = u16::try_from(at / wide).unwrap_or(0);
            let Some(slot) = grid.slot(self.left + x, top + y) else {
                return symbol.is_empty();
            };
            let empty = symbol.trim().is_empty();
            slot.sym.as_str() == symbol
                || (empty && (slot.spacer || slot.sym.blank() || self.ghostly(grid, x, y, top)))
        })
    }

    /// A placeholder or a suggestion, whose first letter a drawn caret covers.
    fn ghostly(&self, grid: &Grid, x: u16, y: u16, top: u16) -> bool {
        let look = |x: u16| grid.slot(self.left + x, top + y).map(|slot| slot.style);
        let covered = grid
            .caret
            .is_some_and(|caret| (caret.x, caret.y) == (self.left + x, top + y));
        look(x).is_some_and(faint) || (covered && look(x + 1).is_some_and(faint))
    }

    /// This box on a screen that shows `line` in it.
    pub(crate) fn settled(&self, grid: &Grid, caret: Caret, line: &Line) -> Option<Self> {
        let rows = self.rows_of(line)?;
        let top = caret.y.checked_sub(rows.carets.get(line.caret)?.1)?;
        Some(
            Self {
                top,
                rows: rows.count,
                ..*self
            }
            .grounded(grid),
        )
    }

    /// With the direction of growth and the last row as the screen has them.
    pub(crate) fn grounded(mut self, grid: &Grid) -> Self {
        let edge = self.top + self.rows;
        let last = (0..grid.rows)
            .rev()
            .find(|&y| !grid.row_text(y).is_empty())
            .unwrap_or(edge)
            .max(edge);
        self.last = last;
        self.manner.single = boxfind::is_agents_view(grid, &self);
        self.manner.packed = self.edge == Edge::Band && grid.outside.packed;
        let spare = grid.rows.saturating_sub(last + 1);
        let outside = &grid.outside;
        self.grows = match (spare, self.edge) {
            (0, _) => Grows::Up,
            _ if outside.floor == Some(edge) => Grows::Up,
            (3.., _) => Grows::Down,
            // Claude Code keeps the last row of the main screen blank.
            (1, Edge::Rule) => Grows::Up,
            // It was seen higher up, so it stands where its text ends.
            (_, Edge::Band) if outside.roams => Grows::Down,
            // Its own lines still stand under it: it shrank from the bottom.
            (2, Edge::Rule) if last > edge => Grows::Down,
            _ => Grows::Unknown,
        };
        self
    }

    /// `state` as the screen has it: its own looks, nothing guessed, and the
    /// suggestion that stands after the text now.
    pub(crate) fn confirmed(&self, grid: &Grid, mut state: State) -> State {
        state.line.killed = false;
        state.line.sent = false;
        let Some(rows) = self.rows_of(&state.line) else {
            return state;
        };
        for (glyph, place) in state.line.glyphs.iter_mut().zip(&rows.glyphs) {
            glyph.guess = false;
            if let Some((x, y)) = *place {
                glyph.style = look(grid, self.left + x, self.top + y);
            }
        }
        if let Some(&(x, y)) = rows.carets.last() {
            state.ghost = self.ghost(grid, self.left + x, self.top + y);
        }
        state
    }

    /// The faint text from column `x` of row `y` on.
    pub(crate) fn ghost(&self, grid: &Grid, x: u16, y: u16) -> Vec<Glyph> {
        let mut ghost = Vec::new();
        for x in x..=self.left + self.manner.width {
            let Some(slot) = grid.slot(x, y) else {
                break;
            };
            if slot.spacer {
                continue;
            }
            let mut glyph = Glyph::new(slot.sym.as_str(), slot.style, false);
            if grid.slot(x + 1, y).is_some_and(|next| next.spacer) {
                glyph.width = 2;
            }
            ghost.push(glyph);
        }
        while ghost.last().is_some_and(|glyph| glyph.sym.blank()) {
            ghost.pop();
        }
        ghost
    }

    /// The cells in which `state` differs from the confirmed screen; `None`
    /// when the change shows rows whose content is not known.
    pub(crate) fn overlay(&self, grid: &Grid, caret: Caret, state: &State) -> Option<Overlay> {
        let rows = self.rows_of(&state.line)?;
        let top = self.top_for(rows.count, grid.rows)?;
        let less = self.rows.saturating_sub(rows.count);
        let edge = self.top + self.rows;
        // What a smaller box lets show: the rows beside it, if they are
        // known to move along; else nothing is drawn.
        let known = match self.grows {
            _ if less == 0 => true,
            _ if state.line.sent => false,
            Grows::Up if less > 2 || self.top <= less + 1 => false,
            // Claude Code changes a hint above its box when text is killed.
            Grows::Up if state.line.killed && self.edge != Edge::Band => false,
            Grows::Up => match grid.outside.uncovers {
                Uncovers::Moved => true,
                Uncovers::Blank => {
                    (0..less).all(|down| grid.row_text(self.top - 2 - down).is_empty())
                }
                Uncovers::Unknown => false,
            },
            Grows::Down => {
                self.edge == Edge::Band
                    || (edge + 1..=self.last).all(|y| grid.row_text(y).is_empty())
            }
            Grows::Unknown => false,
        };
        if !known {
            return None;
        }
        let place = rows.carets.get(state.line.caret)?;
        let mut out = Drawing {
            grid,
            look: match caret.kind {
                CaretKind::Drawn(look) => Some(look),
                CaretKind::Hardware => None,
            },
            at: (self.left + place.0, top + place.1),
            cells: Vec::new(),
        };
        if top != self.top {
            // The upper edge moves as it is, and what was above it comes
            // down behind it.
            out.row(self.top - 1, top - 1);
            for down in 0..less {
                out.row(self.top - 2 - down, top - 2 - down);
            }
        }
        for y in 0..rows.count {
            self.text_row(&mut out, &rows, state, top, y);
        }
        let below = top + rows.count;
        if below != edge && self.grows == Grows::Down {
            // Hints under a rule come and go with the text; lines under a
            // band stay and move.
            let last = match self.edge {
                Edge::Band => self.last,
                _ => edge,
            };
            for y in edge..=last {
                out.row(y, below + (y - edge));
            }
            for y in below + (last - edge) + 1..=last {
                for x in 0..grid.cols {
                    out.put(x, y, " ", Style::default(), 1, false);
                }
            }
        }
        Some(Overlay {
            caret: Some(out.at),
            cells: out.cells,
        })
    }

    fn text_row(&self, out: &mut Drawing<'_>, rows: &Rows, state: &State, top: u16, y: u16) {
        let grid = out.grid;
        let on = |x: u16| look(grid, x, self.top);
        for x in 0..self.left {
            if y == 0 && x == self.mark() && state.line.mode != self.mode(grid, self.top) {
                let (mark, style) = match (state.line.mode, &grid.outside.mark) {
                    (Some(mode), _) => (mode.to_string(), on(x)),
                    (None, Some((mark, style))) => (mark.clone(), *style),
                    (None, None) => (" ".to_owned(), on(x)),
                };
                out.put(x, top, &mark, style, 1, false);
                continue;
            }
            match grid.slot(x, self.top) {
                Some(slot) if y == 0 || self.edge == Edge::Frame && x == 0 => {
                    out.copy(slot, x, top + y);
                }
                _ => out.blank(x, top + y, on(x)),
            }
        }
        let mut from = self.left;
        let mut put = |out: &mut Drawing<'_>, x: u16, glyph: &Glyph| {
            for x in from..x {
                out.blank(x, top + y, self.ground(grid));
            }
            let style = Style {
                bg: self.ground(grid).bg,
                ..glyph.style
            };
            let style = if glyph.guess { style } else { glyph.style };
            out.put(
                x,
                top + y,
                glyph.sym.as_str(),
                style,
                glyph.width,
                glyph.guess,
            );
            from = x + u16::from(glyph.width);
        };
        for (glyph, place) in state.line.glyphs.iter().zip(&rows.glyphs) {
            if let Some((x, row)) = *place
                && row == y
            {
                put(out, self.left + x, glyph);
            }
        }
        if let Some(&(x, row)) = rows.carets.last()
            && row == y
        {
            let mut x = self.left + x;
            for glyph in &state.ghost {
                put(out, x, glyph);
                x += u16::from(glyph.width);
            }
        }
        let end = match self.edge {
            Edge::Frame => self.left + self.manner.width + 1,
            _ => grid.cols,
        };
        for x in from..end {
            out.blank(x, top + y, self.ground(grid));
        }
        for x in end..grid.cols {
            if let Some(slot) = grid.slot(x, self.top) {
                out.copy(slot, x, top + y);
            }
        }
    }

    /// The look of the box where nothing stands.
    fn ground(&self, grid: &Grid) -> Style {
        let x = self.left + self.manner.width;
        let bg = grid.slot(x, self.top).map_or(0, |slot| slot.style.bg);
        let drawn = grid
            .caret
            .is_some_and(|caret| (caret.x, caret.y) == (x, self.top));
        Style {
            bg: if drawn { 0 } else { bg },
            ..Style::default()
        }
    }
}

/// Collects the cells that differ from the screen.
struct Drawing<'a> {
    grid: &'a Grid,
    /// The look of a caret the program paints.
    look: Option<Style>,
    at: (u16, u16),
    cells: Vec<OverlayCell>,
}

impl Drawing<'_> {
    fn put(&mut self, x: u16, y: u16, symbol: &str, style: Style, width: u8, guess: bool) {
        let mut style = style;
        if (x, y) == self.at
            && let Some(look) = self.look
        {
            if look.reversed() {
                style.modifier |= Style::REVERSED;
            } else {
                style = look;
            }
        }
        let symbol = if symbol.is_empty() { " " } else { symbol };
        let same = self.grid.slot(x, y).is_some_and(|slot| {
            let blank = slot.sym.blank() && symbol.trim().is_empty();
            !slot.spacer
                && (slot.sym.as_str() == symbol || blank)
                && (slot.style == style || blank && plain(slot.style) == plain(style))
        });
        if !same || guess {
            self.cells.push(OverlayCell {
                x,
                y,
                symbol: symbol.to_owned(),
                style,
                width,
                unconfirmed: guess,
            });
        }
    }

    fn blank(&mut self, x: u16, y: u16, style: Style) {
        self.put(x, y, " ", style, 1, false);
    }

    fn copy(&mut self, slot: &Slot, x: u16, y: u16) {
        if slot.spacer {
            return;
        }
        let wide = self.grid.cols > x + 1 && slot.sym.as_str().chars().any(wide);
        let (symbol, style) = (slot.sym.as_str().to_owned(), slot.style);
        self.put(x, y, &symbol, style, if wide { 2 } else { 1 }, false);
    }

    /// Row `from` of the screen, drawn on row `to`.
    fn row(&mut self, from: u16, to: u16) {
        let grid = self.grid;
        for x in 0..grid.cols {
            if let Some(slot) = grid.slot(x, from) {
                self.copy(slot, x, to);
            }
        }
    }
}

fn wide(c: char) -> bool {
    unicode_width::UnicodeWidthChar::width(c) == Some(2)
}

/// What shows of a blank cell's look.
fn plain(style: Style) -> (u32, bool) {
    (style.bg, style.reversed())
}

/// A cell's look without a drawn caret on it.
fn look(grid: &Grid, x: u16, y: u16) -> Style {
    let style = grid
        .slot(x, y)
        .map_or_else(Style::default, |slot| slot.style);
    match grid.caret {
        Some(caret) if (caret.x, caret.y) == (x, y) => crate::draw::under_caret(grid, style),
        _ => style,
    }
}

/// Whether a mark that starts an input text stands here.
pub(crate) fn marks(grid: &Grid, x: u16, y: u16) -> bool {
    let sigil = |slot: &Slot| matches!(slot.sym.as_str(), "❯" | "›" | ">" | "!" | "#" | "&");
    grid.slot(x, y).is_some_and(sigil)
}

/// A rule over the whole width, perhaps with a few words set into it.
pub(crate) fn is_rule(grid: &Grid, y: u16) -> bool {
    let line = |x: u16| grid.slot(x, y).is_some_and(|slot| slot.sym.as_str() == "─");
    let count = (0..grid.cols).filter(|&x| line(x)).count();
    grid.cols > 0 && line(0) && line(grid.cols - 1) && count * 5 >= usize::from(grid.cols) * 3
}

/// The upper or lower side of a frame over the whole width.
pub(crate) fn framed(grid: &Grid, y: u16, corner: char) -> bool {
    let text = grid.row_text(y);
    text.starts_with(corner)
        && text.ends_with(if corner == '╭' { '╮' } else { '╯' })
        && text.chars().filter(|&c| c == '─').count() * 5 >= usize::from(grid.cols) * 3
}

/// The state of `states` that the screen shows, or `None`.
pub(crate) fn fit(shape: Shape, grid: &Grid, caret: Caret, states: &[&State]) -> Option<usize> {
    states
        .iter()
        .position(|state| shape.shows(grid, caret, &state.line))
}
