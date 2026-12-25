//! Every screen a session went through, small enough to keep: symbols are
//! numbers, and rows that did not change are shared.

use crate::caret::{self, Caret};
use rustc_hash::FxHashMap;
use sheprd_backend::{CursorState, PaneSurfacePatchRow};
use sheprd_client::protocol::CellData;
use sheprd_terminal::{Damage, HIDDEN};
use std::sync::Arc;
use yebisu_predict::{Cursor, Screen, Style};

/// The look of an empty cell. Spaces, no-break spaces and a wide
/// character's second column all look like it.
pub const BLANK: u32 = 0;
/// The look of a symbol the session neither showed nor typed.
pub const UNKNOWN: u32 = u32::MAX;

/// Symbols by number; the number is also how a cell looks.
#[derive(Debug)]
pub struct Symbols {
    ids: FxHashMap<Box<str>, u32>,
    texts: Vec<Box<str>>,
}

impl Default for Symbols {
    fn default() -> Self {
        Self {
            ids: FxHashMap::default(),
            texts: vec![" ".into()],
        }
    }
}

impl Symbols {
    fn is_blank(symbol: &str) -> bool {
        matches!(symbol, "" | " " | "\0" | "\u{a0}" | "\u{3000}")
    }

    pub fn intern(&mut self, symbol: &str) -> u32 {
        if symbol == " " {
            return BLANK;
        }
        if let Some(id) = self.ids.get(symbol) {
            return *id;
        }
        let id = u32::try_from(self.texts.len()).unwrap_or(UNKNOWN);
        self.texts.push(symbol.into());
        self.ids.insert(symbol.into(), id);
        id
    }

    pub fn text(&self, id: u32) -> &str {
        usize::try_from(id)
            .ok()
            .and_then(|id| self.texts.get(id))
            .map_or("\u{fffd}", |text| text)
    }

    /// How `symbol` looks, or `UNKNOWN` when no screen of the session has it.
    pub fn look(&self, symbol: &str) -> u32 {
        if Self::is_blank(symbol) {
            return BLANK;
        }
        self.ids.get(symbol).copied().unwrap_or(UNKNOWN)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cell {
    /// The exact symbol, as the engine reads it.
    pub symbol: u32,
    /// What it looks like: `BLANK` or the symbol.
    pub look: u32,
    pub style: Style,
    pub spacer: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub struct Row {
    pub cells: Box<[Cell]>,
    /// Columns where one lone glyph is in reverse video.
    pub reversed: Box<[u16]>,
    /// Columns whose cell stands out from both neighbours, by reverse video
    /// or by its own background.
    pub painted: Box<[u16]>,
}

impl Row {
    pub fn new(cells: Vec<Cell>) -> Self {
        let reversed = caret::lone_reversed(&cells);
        let painted = caret::painted(&cells);
        Self {
            cells: cells.into(),
            reversed: reversed.into(),
            painted: painted.into(),
        }
    }
}

/// The modes the engine is told beside the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ScreenModes {
    pub bracketed_paste: bool,
    pub alternate_screen: bool,
}

#[derive(Clone, Debug)]
pub struct State {
    /// When the server had this screen.
    pub t: u64,
    pub rows: Vec<Arc<Row>>,
    pub cursor: Option<Cursor>,
    pub caret: Option<Caret>,
    pub modes: ScreenModes,
}

impl State {
    pub fn row(&self, y: i32) -> Option<&Row> {
        self.rows.get(usize::try_from(y).ok()?).map(|row| &**row)
    }

    /// The caret's own row.
    pub fn line(&self) -> Option<(&Row, Caret)> {
        let caret = self.caret?;
        Some((self.row(i32::from(caret.y))?, caret))
    }
}

/// The server's screens in time order; there is always one.
#[derive(Debug)]
pub struct Timeline {
    pub symbols: Symbols,
    pub states: Vec<State>,
}

impl Timeline {
    /// A blank screen at time 0.
    pub fn new(cols: u16, rows: u16) -> Self {
        let blank = Cell {
            symbol: BLANK,
            look: BLANK,
            style: Style::default(),
            spacer: false,
        };
        let row = Arc::new(Row::new(vec![blank; usize::from(cols)]));
        Self {
            symbols: Symbols::default(),
            states: vec![State {
                t: 0,
                rows: vec![row; usize::from(rows)],
                cursor: None,
                caret: None,
                modes: ScreenModes::default(),
            }],
        }
    }

    /// Adds the screen after `damage`; nothing when it changed nothing.
    pub fn push(&mut self, t: u64, damage: &Damage, modes: ScreenModes) {
        let Some(last) = self.states.last() else {
            return;
        };
        let (mut rows, before, previous) = (last.rows.clone(), last.cursor, last.caret);
        let mut changed = last.modes != modes;
        let cursor = match damage {
            Damage::Full(frame) => {
                let width = usize::from(frame.width).max(1);
                let height = usize::from(frame.height);
                if rows.len() != height {
                    changed = true;
                    let blank = Arc::new(Row::new(Vec::new()));
                    rows.resize(height, blank);
                }
                for (y, cells) in frame.cells.chunks(width).enumerate() {
                    changed |= self.replace(&mut rows, y, cells);
                }
                frame.cursor.as_ref()
            }
            Damage::Rows {
                rows: patches,
                cursor,
            } => {
                for PaneSurfacePatchRow { y, cells, .. } in patches {
                    changed |= self.replace(&mut rows, usize::from(*y), cells);
                }
                cursor.as_ref()
            }
        };
        let cursor = cursor.map(read_cursor);
        if !changed && cursor == before {
            return;
        }
        let caret = caret::detect(&rows, cursor, previous);
        self.states.push(State {
            t,
            rows,
            cursor,
            caret,
            modes,
        });
    }

    /// Whether the row changed.
    fn replace(&mut self, rows: &mut [Arc<Row>], y: usize, cells: &[CellData]) -> bool {
        let cells: Vec<Cell> = cells
            .iter()
            .map(|cell| {
                let symbol = self.symbols.intern(&cell.symbol);
                let hidden = cell.modifier & HIDDEN != 0;
                Cell {
                    symbol,
                    look: if hidden || Symbols::is_blank(&cell.symbol) {
                        BLANK
                    } else {
                        symbol
                    },
                    style: Style {
                        fg: cell.fg,
                        bg: cell.bg,
                        modifier: cell.modifier,
                    },
                    spacer: cell.skip,
                }
            })
            .collect();
        match rows.get_mut(y) {
            Some(row) if *row.cells != *cells => {
                *row = Arc::new(Row::new(cells));
                true
            }
            _ => false,
        }
    }

    pub fn state(&self, index: usize) -> &State {
        &self.states[index.min(self.states.len() - 1)]
    }

    /// The last screen at or before `t`.
    pub fn at(&self, t: u64) -> usize {
        self.states
            .partition_point(|state| state.t <= t)
            .saturating_sub(1)
    }

    /// One row of one screen as text, right-trimmed.
    pub fn text_at(&self, index: usize, y: i32) -> String {
        self.state(index)
            .row(y)
            .map(|row| crate::shown::line_text(self, &row.cells))
            .unwrap_or_default()
    }

    pub fn view(&self, index: usize) -> View<'_> {
        View {
            timeline: self,
            state: self.state(index),
        }
    }
}

fn read_cursor(cursor: &CursorState) -> Cursor {
    Cursor {
        x: cursor.x,
        y: cursor.y,
        visible: cursor.visible,
        shape: cursor.shape,
    }
}

/// One screen as the engine reads it.
#[derive(Clone, Copy, Debug)]
pub struct View<'a> {
    timeline: &'a Timeline,
    state: &'a State,
}

impl Screen for View<'_> {
    fn size(&self) -> (u16, u16) {
        let side = |length: usize| u16::try_from(length).unwrap_or(u16::MAX);
        let cols = self.state.rows.first().map_or(0, |row| row.cells.len());
        (side(cols), side(self.state.rows.len()))
    }

    fn cell(&self, x: u16, y: u16) -> Option<yebisu_predict::Cell<'_>> {
        let row = self.state.rows.get(usize::from(y))?;
        let cell = row.cells.get(usize::from(x))?;
        Some(yebisu_predict::Cell {
            symbol: self.timeline.symbols.text(cell.symbol),
            style: cell.style,
            spacer: cell.spacer,
        })
    }

    fn cursor(&self) -> Option<Cursor> {
        self.state.cursor
    }
}
