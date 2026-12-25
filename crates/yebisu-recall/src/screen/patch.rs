//! What a drawing cannot say, as data: cells no program could print in place
//! (half of a wide character), cursors, and the state no sequence sets.
//!
//! [`Patch::between`] compares two emulators, so what it leaves out is equal
//! by construction. [`Patch::apply`] takes data from a file: every number is
//! checked against the screen before it is used.

use crate::tap::{Observer, Tap, columns};
use alacritty_terminal::{
    grid::{Cursor, Dimensions, Grid},
    index::{Column, Line},
    term::cell::{Cell, Flags, Hyperlink},
    vte::ansi::{CharsetIndex, Color, NamedColor, Rgb, StandardCharset},
};
use serde::{Deserialize, Serialize};

/// Text of one cell: a character and its marks.
const MAX_CELL_TEXT: usize = 256;

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Patch {
    /// Bytes of the drawing that this completes; what follows them is output
    /// the program had begun and not ended.
    pub drawn: usize,
    /// The primary screen under an alternate one.
    #[serde(skip_serializing_if = "Option::is_none")]
    hidden: Option<Side>,
    shown: Side,
    #[serde(skip_serializing_if = "Option::is_none")]
    alternate_saved: Option<Place>,
    /// The alternate screen was entered by one of the two older modes.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    shares_cursor: bool,
    /// The character that `CSI b` repeats.
    preceding: Option<char>,
    #[serde(skip_serializing_if = "Option::is_none")]
    titles: Option<Titles>,
}

/// One of the two screens.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
struct Side {
    /// Whole rows, by their line: negative ones are history.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    rows: Vec<(i32, Vec<Run>)>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cursor: Option<Place>,
    #[serde(skip_serializing_if = "Option::is_none")]
    saved: Option<Place>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Titles {
    now: Option<String>,
    saved: Vec<Option<String>>,
}

/// Equal cells next to each other.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Run(usize, Form);

/// A cell. The numbers are the emulator's own (`alacritty_terminal` 0.26):
/// flags as its bits, colours as [`color_code`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Form {
    #[serde(rename = "t")]
    text: String,
    #[serde(rename = "f")]
    fg: u32,
    #[serde(rename = "b")]
    bg: u32,
    #[serde(rename = "s")]
    flags: u16,
    #[serde(rename = "u", default, skip_serializing_if = "Option::is_none")]
    underline: Option<u32>,
    #[serde(rename = "l", default, skip_serializing_if = "Option::is_none")]
    link: Option<String>,
}

/// A cursor: where it is and what it prints with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Place {
    line: i32,
    column: usize,
    wraps: bool,
    pen: Form,
    /// Whether each of the four character sets draws lines.
    lines: [bool; 4],
}

const CHARSETS: [CharsetIndex; 4] = [
    CharsetIndex::G0,
    CharsetIndex::G1,
    CharsetIndex::G2,
    CharsetIndex::G3,
];
const INDEXED: u32 = 1 << 16;
const SPEC: u32 = 1 << 24;

fn color_code(color: Color) -> u32 {
    match color {
        Color::Named(name) => name as u32,
        Color::Indexed(index) => INDEXED | u32::from(index),
        Color::Spec(rgb) => SPEC | u32::from_be_bytes([0, rgb.r, rgb.g, rgb.b]),
    }
}

/// Unknown codes become the default text colour, or `other`.
fn color(code: u32, other: NamedColor) -> Color {
    const NAMES: [NamedColor; 16] = [
        NamedColor::Black,
        NamedColor::Red,
        NamedColor::Green,
        NamedColor::Yellow,
        NamedColor::Blue,
        NamedColor::Magenta,
        NamedColor::Cyan,
        NamedColor::White,
        NamedColor::BrightBlack,
        NamedColor::BrightRed,
        NamedColor::BrightGreen,
        NamedColor::BrightYellow,
        NamedColor::BrightBlue,
        NamedColor::BrightMagenta,
        NamedColor::BrightCyan,
        NamedColor::BrightWhite,
    ];
    let [kind, r, g, b] = code.to_be_bytes();
    if kind == 1 {
        return Color::Spec(Rgb { r, g, b });
    }
    if code & INDEXED != 0 {
        return Color::Indexed(b);
    }
    let named = usize::try_from(code).ok().and_then(|at| NAMES.get(at));
    Color::Named(match named {
        Some(name) => *name,
        None if code == NamedColor::Foreground as u32 => NamedColor::Foreground,
        None if code == NamedColor::Background as u32 => NamedColor::Background,
        None => other,
    })
}

impl Form {
    fn of(cell: &Cell) -> Self {
        let marks = cell.zerowidth().unwrap_or(&[]);
        Self {
            text: std::iter::once(&cell.c).chain(marks).collect(),
            fg: color_code(cell.fg),
            bg: color_code(cell.bg),
            flags: cell.flags.bits(),
            underline: cell.underline_color().map(color_code),
            link: cell.hyperlink().map(|link| link.uri().to_owned()),
        }
    }

    /// The cell, or a blank one if no program could have made it.
    fn cell(&self) -> Cell {
        let flags = Flags::from_bits_truncate(self.flags);
        let mut text = self.text.chars();
        let first = text.next().unwrap_or(' ');
        let width = if flags.contains(Flags::WIDE_CHAR) {
            2
        } else {
            1
        };
        if self.text.len() > MAX_CELL_TEXT || (first != '\t' && columns(first) != width) {
            return Cell::default();
        }
        let mut cell = Cell {
            c: first,
            fg: color(self.fg, NamedColor::Foreground),
            bg: color(self.bg, NamedColor::Background),
            flags,
            extra: None,
        };
        for mark in text.filter(|mark| columns(*mark) == 0) {
            cell.push_zerowidth(mark);
        }
        if let Some(code) = self.underline {
            cell.set_underline_color(Some(color(code, NamedColor::Foreground)));
        }
        if let Some(address) = &self.link {
            cell.set_hyperlink(Some(Hyperlink::new(Some(""), address.clone())));
        }
        cell
    }
}

impl Place {
    fn of(cursor: &Cursor<Cell>) -> Self {
        Self {
            line: cursor.point.line.0,
            column: cursor.point.column.0,
            wraps: cursor.input_needs_wrap,
            pen: Form::of(&cursor.template),
            lines: CHARSETS.map(|index| cursor.charsets[index] != StandardCharset::Ascii),
        }
    }

    fn cursor(&self, cols: usize, rows: usize) -> Cursor<Cell> {
        let mut cursor = Cursor::<Cell>::default();
        cursor.point.line = Line(self.line.clamp(0, rows as i32 - 1));
        cursor.point.column = Column(self.column.min(cols - 1));
        cursor.input_needs_wrap = self.wraps;
        cursor.template = self.pen.cell();
        for (index, lines) in CHARSETS.into_iter().zip(self.lines) {
            if lines {
                cursor.charsets[index] = StandardCharset::SpecialCharacterAndLineDrawing;
            }
        }
        cursor
    }

    /// `Some` if `have` has to be moved to get `want`.
    fn change(want: &Cursor<Cell>, have: &Cursor<Cell>) -> Option<Self> {
        let want = Self::of(want);
        (want != Self::of(have)).then_some(want)
    }
}

/// Whether two cells are the same to a viewer and to a program. `Cell`'s own
/// comparison tells no extra from an empty extra.
fn same(a: &Cell, b: &Cell) -> bool {
    (a.c, a.fg, a.bg, a.flags) == (b.c, b.fg, b.bg, b.flags)
        && (a.extra == b.extra
            || (a.zerowidth().unwrap_or(&[]) == b.zerowidth().unwrap_or(&[])
                && a.underline_color() == b.underline_color()
                && a.hyperlink() == b.hyperlink()))
}

impl Side {
    fn between(want: &Grid<Cell>, have: &Grid<Cell>) -> Self {
        let first = -(want.history_size().min(have.history_size()) as i32);
        let rows = (first..want.screen_lines() as i32).filter_map(|line| {
            let (want, have) = (&want[Line(line)][..], &have[Line(line)][..]);
            let differs = want.iter().zip(have).any(|(a, b)| !same(a, b));
            differs.then(|| (line, runs(want)))
        });
        Self {
            rows: rows.collect(),
            cursor: Place::change(&want.cursor, &have.cursor),
            saved: Place::change(&want.saved_cursor, &have.saved_cursor),
        }
    }

    fn apply(&self, grid: &mut Grid<Cell>) {
        let (cols, rows) = (grid.columns(), grid.screen_lines());
        let lines = -(grid.history_size() as i32)..rows as i32;
        for (line, runs) in &self.rows {
            let width = runs
                .iter()
                .try_fold(0_usize, |sum, run| sum.checked_add(run.0));
            if !lines.contains(line) || width != Some(cols) {
                continue;
            }
            let mut column = 0;
            for Run(count, form) in runs {
                let cell = form.cell();
                for _ in 0..*count {
                    grid[Line(*line)][Column(column)] = cell.clone();
                    column += 1;
                }
            }
        }
        if let Some(place) = &self.cursor {
            grid.cursor = place.cursor(cols, rows);
        }
        if let Some(place) = &self.saved {
            grid.saved_cursor = place.cursor(cols, rows);
        }
    }
}

fn runs(cells: &[Cell]) -> Vec<Run> {
    let mut runs: Vec<Run> = Vec::new();
    for cell in cells {
        let form = Form::of(cell);
        match runs.last_mut() {
            Some(run) if run.1 == form => run.0 += 1,
            _ => runs.push(Run(1, form)),
        }
    }
    runs
}

impl Patch {
    /// What turns `have`, which applied the drawing of `want`, into `want`.
    pub fn between<A: Observer, B: Observer>(want: &mut Tap<A>, have: &mut Tap<B>) -> Self {
        let alternate = want.alternate();
        let hidden = alternate
            .then(|| want.with_primary(|want| have.with_primary(|have| Side::between(want, have))));
        let (now, was) = (want.shadow(), have.shadow());
        let titles = (&now.title, &now.titles) != (&was.title, &was.titles);
        Self {
            drawn: 0,
            hidden: hidden.filter(|side| *side != Side::default()),
            shown: Side::between(want.grid(), have.grid()),
            alternate_saved: (!alternate)
                .then(|| Place::change(&now.alt_saved, &was.alt_saved))
                .flatten(),
            shares_cursor: now.shares_cursor,
            preceding: now.preceding,
            titles: titles.then(|| Titles {
                now: now.title.clone(),
                saved: now.titles.clone(),
            }),
        }
    }

    pub fn apply<O: Observer>(&self, tap: &mut Tap<O>) {
        let (cols, rows) = (tap.cols(), tap.rows());
        if let Some(side) = &self.hidden {
            tap.patch_primary(|grid| side.apply(grid));
        }
        if let Some(place) = &self.alternate_saved {
            tap.set_alternate_saved(place.cursor(cols, rows));
        }
        self.shown.apply(tap.grid_mut());
        tap.set_shares_cursor(self.shares_cursor);
        if let Some(titles) = &self.titles {
            tap.set_titles(titles.now.clone(), &titles.saved);
        }
        tap.set_preceding(self.preceding);
    }
}

/// Everything that a drawing with its patch must bring back, for tests: the
/// parts of the mirrored state that are compared as they are.
#[cfg(test)]
pub(super) fn plain_state(shadow: &crate::tap::Shadow) -> impl PartialEq + std::fmt::Debug + use<> {
    (
        shadow.region.clone(),
        shadow.tabs.clone(),
        shadow.charset,
        shadow.title.clone(),
        shadow.titles.clone(),
        shadow.preceding,
        shadow.shares_cursor,
    )
}
