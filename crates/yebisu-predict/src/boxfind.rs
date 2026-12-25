//! Finds an agent's input box around the caret and reads the text in it.
//! A box is told by the marks it draws, never by a program's version; what
//! does not look exactly like one of them is left to `field.rs`.

use crate::{
    Hint, Style,
    boxed::{Edge, Grows, Shape, framed, is_rule, marks},
    boxkeys::Manner,
    field::{Field, Found, Wrap, faint},
    grid::{Caret, CaretKind, Grid},
    line::{Glyph, Line},
    wrap::{self, JOINTS, Rule},
};

/// Rows of text beyond which no box is looked for.
const MAX_ROWS: u16 = 60;

/// Programs that draw no such box but may show text that looks like one.
const OTHERS: [&str; 16] = [
    // keep-sorted start
    "bash", "dash", "emacs", "fish", "ksh", "less", "man", "more", "nano", "nvim", "sh", "su",
    "sudo", "vi", "vim", "zsh",
    // keep-sorted end
];

/// What is known about the caret's surroundings beside the screen itself.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Outside {
    /// The program is known to be something else (a shell, an editor).
    other: bool,
    /// The box was seen in vim's insert mode, so that a box without that
    /// note takes keys as commands.
    pub(crate) modal: bool,
    /// The row of a box's lower edge when the box stood on the bottom of the
    /// screen: its lines below may go blank without the box moving.
    pub(crate) floor: Option<u16>,
    /// A box was seen with room under it: it stands where the text above it
    /// ends, not on the bottom of the screen.
    pub(crate) roams: bool,
    /// A caret stood behind a full row of Codex's box.
    pub(crate) packed: bool,
    /// The look of the text last seen in a box.
    pub(crate) letters: Option<Style>,
    /// The rows above the box, the nearest first.
    above: Vec<String>,
    /// The mark of a box in its usual mode, with its look.
    pub(crate) mark: Option<(String, Style)>,
    /// What a growing box did to these rows.
    pub(crate) uncovers: Uncovers,
}

/// What stands above a box once it shrinks again.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Uncovers {
    #[default]
    Unknown,
    /// The rows above were blank before and after the box grew: whether they
    /// moved along or were covered, a blank row comes back.
    Blank,
    /// The rows above moved along with its upper edge, and come back.
    Moved,
}

/// How many rows above a box are watched.
const WATCHED: u16 = 4;

fn above(grid: &Grid, shape: &Shape) -> Vec<String> {
    let edge = shape.top.saturating_sub(1);
    (edge.saturating_sub(WATCHED)..edge)
        .rev()
        .map(|y| grid.row_text(y))
        .collect()
}

/// A box that stood as `before` stands as `now`: if it grew upwards, either
/// what was above it moved along or it was covered.
pub(crate) fn watch(grid: &mut Grid, before: &Shape, now: &Shape) {
    if now.rows > before.rows && now.top < before.top {
        let rows = above(grid, now);
        let same = rows
            .iter()
            .zip(&grid.outside.above)
            .all(|(now, before)| now == before);
        grid.outside.uncovers = match (same, rows.iter().all(String::is_empty)) {
            (false, _) => Uncovers::Unknown,
            (true, true) => Uncovers::Blank,
            (true, false) => Uncovers::Moved,
        };
    }
}

impl Outside {
    pub(crate) fn hear(&mut self, hint: &Hint<'_>, moved: bool) {
        let other = hint.program.is_some_and(|program| {
            let name = program.rsplit('/').next().unwrap_or(program);
            OTHERS.contains(&name.trim_start_matches('-'))
        });
        if moved || other != self.other {
            *self = Self::default();
        }
        self.other = other;
    }
}

/// What stands around the caret.
pub(crate) enum Sight {
    /// No box: the caret's line is read as a line editor's.
    None,
    /// A box that does not take text now, or one not understood.
    Closed,
    Open(Found),
}

pub(crate) fn find(grid: &Grid, caret: Caret) -> Sight {
    if grid.outside.other {
        return Sight::None;
    }
    let Some(shape) = ruled(grid, caret)
        .or_else(|| frame(grid, caret))
        .or_else(|| band(grid, caret))
    else {
        return if odd(grid, caret) {
            Sight::Closed
        } else {
            Sight::None
        };
    };
    let shape = shape.grounded(grid);
    if commands(grid, &shape) {
        return Sight::Closed;
    }
    match read(grid, caret, &shape) {
        Some((line, ghost)) => Sight::Open(Found {
            field: field(shape),
            line,
            ghost,
        }),
        None => Sight::Closed,
    }
}

pub(crate) fn field(shape: Shape) -> Field {
    Field {
        top: shape.top,
        left: shape.left,
        cont: shape.left,
        right: shape.left + shape.manner.width,
        wrap: Wrap::Box(shape),
    }
}

/// Keeps what this very screen tells, whether or not its text is understood.
pub(crate) fn notice(grid: &mut Grid) {
    if let Some(caret) = grid.caret
        && let Some(shape) = band(grid, caret)
    {
        grid.outside.packed |= caret.x == shape.left + shape.manner.width;
    }
}

/// A marked text between rules whose rows are not indented: a box, but none
/// that is understood.
fn odd(grid: &Grid, caret: Caret) -> bool {
    let near = caret.y.saturating_sub(MAX_ROWS)..caret.y;
    let below = caret.y + 1..grid.rows.min(caret.y + MAX_ROWS);
    let above = near.rev().find(|&y| is_rule(grid, y));
    above.is_some_and(|y| marks(grid, 0, y + 1) && grid.blank(1, y + 1))
        && below.into_iter().any(|y| is_rule(grid, y))
}

/// Keeps what this screen tells about boxes for later screens.
pub(crate) fn remember(grid: &mut Grid, field: &Field, line: &Line) {
    let Wrap::Box(shape) = field.wrap else {
        return;
    };
    grid.outside.above = above(grid, &shape);
    grid.outside.roams |= shape.last + 3 < grid.rows;
    if shape.last + 1 == grid.rows {
        grid.outside.floor = Some(shape.top + shape.rows);
    }
    let insert = under(grid, &shape).any(|text| text.contains("-- INSERT --"));
    grid.outside.modal |= insert;
    if let Some(glyph) = line.glyphs.last() {
        grid.outside.letters = Some(glyph.style);
    }
    if line.mode.is_none()
        && let Some(slot) = grid.slot(shape.mark(), shape.top)
    {
        grid.outside.mark = Some((slot.sym.as_str().to_owned(), slot.style));
    }
}

/// A list of commands to choose from is open beside the box.
pub(crate) fn lists_commands(grid: &Grid, shape: &Shape) -> bool {
    let row = |y: u16| {
        let text = grid.row_text(y);
        let text = text.trim_start_matches([' ', '\u{a0}', '❯', '›']);
        text.starts_with('/')
    };
    let near = shape.top.saturating_sub(14)..shape.top.saturating_sub(1);
    near.chain(shape.top + shape.rows + 1..grid.rows).any(row)
}

/// Claude Code's view of its agents, whose input breaks its rows otherwise:
/// what its last line offers, for an empty text and for any other.
pub(crate) fn is_agents_view(grid: &Grid, shape: &Shape) -> bool {
    let offers = ["enter to create", "enter to return"];
    under(grid, shape).any(|text| offers.iter().any(|offer| text.contains(offer)))
}

/// The rows under a box, without the box's own edge.
fn under<'a>(grid: &'a Grid, shape: &Shape) -> impl Iterator<Item = String> + 'a {
    (shape.top + shape.rows + 1..grid.rows).map(|y| grid.row_text(y))
}

/// The box says that it takes keys as commands: vim's normal mode.
fn commands(grid: &Grid, shape: &Shape) -> bool {
    let mut insert = false;
    for text in under(grid, shape) {
        let told = ["-- NORMAL --", "-- VISUAL", "-- REPLACE --", "Vim: Normal"];
        // Codex 0.180 names the mode alone, at the right end of its lines.
        let named = text.ends_with(" NORMAL") || text.ends_with(" REPLACE");
        if named || told.iter().any(|mark| text.contains(mark)) {
            return true;
        }
        insert |= text.contains("-- INSERT --");
    }
    grid.outside.modal && !insert
}

/// Claude Code 2: text between two rules, `❯ ` before its first row.
fn ruled(grid: &Grid, caret: Caret) -> Option<Shape> {
    let near = caret.y.saturating_sub(MAX_ROWS)..caret.y;
    let above = near.rev().find(|&y| is_rule(grid, y))?;
    let below = (caret.y + 1..grid.rows.min(caret.y + MAX_ROWS)).find(|&y| is_rule(grid, y))?;
    let left = 2;
    sigiled(grid, above + 1, below, left).then_some(())?;
    Some(Shape {
        manner: Manner {
            rule: Rule::Words,
            width: grid.cols.checked_sub(4)?,
            old: caret.kind != CaretKind::Hardware && !grid.parked,
            single: false,
            packed: false,
        },
        edge: Edge::Rule,
        grows: Grows::Unknown,
        top: above + 1,
        rows: below - above - 1,
        left,
        last: below,
    })
}

/// Claude Code 1: `│ > text │` in a round frame over the whole width.
fn frame(grid: &Grid, caret: Caret) -> Option<Shape> {
    let side = |x: u16, y: u16| grid.slot(x, y).is_some_and(|slot| slot.sym.as_str() == "│");
    let right = grid.cols.checked_sub(1)?;
    let inner = |y: u16| side(0, y) && side(right, y);
    if !inner(caret.y) {
        return None;
    }
    let above = (0..caret.y).rev().find(|&y| !inner(y))?;
    let below = (caret.y..grid.rows).find(|&y| !inner(y))?;
    let (top, left) = (above + 1, 4);
    let known = framed(grid, above, '╭')
        && framed(grid, below, '╰')
        && marks(grid, 2, top)
        && grid.blank(3, top)
        && (top + 1..below).all(|y| (1..left).all(|x| grid.blank(x, y)));
    known.then_some(Shape {
        manner: Manner {
            rule: Rule::Words,
            width: grid.cols.checked_sub(8)?,
            old: true,
            single: false,
            packed: false,
        },
        edge: Edge::Frame,
        grows: Grows::Unknown,
        top,
        rows: below - above - 1,
        left,
        last: below,
    })
}

/// Codex: `› ` before the first row, a blank row above and below, and lines
/// about the session under it.
fn band(grid: &Grid, caret: Caret) -> Option<Shape> {
    if caret.kind != CaretKind::Hardware || caret.x < 2 {
        return None;
    }
    let bare = |y: u16| grid.blank(0, y) && grid.blank(1, y);
    let mut top = caret.y;
    while !marks(grid, 0, top) {
        if !bare(top) || caret.y - top > MAX_ROWS {
            return None;
        }
        top = top.checked_sub(1)?;
    }
    let sigil = grid.slot(0, top)?.sym.as_str();
    let above = top.checked_sub(1)?;
    if !matches!(sigil, "›" | "!") || !grid.blank(1, top) || !grid.row_text(above).is_empty() {
        return None;
    }
    // The lines about the session: the last lines on the screen, indented
    // like the text, with one blank row before them.
    let full = |y: u16| !grid.row_text(y).is_empty();
    let last = (caret.y + 1..grid.rows).rev().find(|&y| full(y))?;
    let below = (caret.y + 1..last).rev().find(|&y| !full(y))?;
    if !(top + 1..=last).all(bare) || last - below > 12 {
        return None;
    }
    Some(Shape {
        manner: Manner {
            rule: Rule::Breaks,
            width: grid.cols.checked_sub(3)?,
            old: false,
            single: false,
            packed: false,
        },
        edge: Edge::Band,
        grows: Grows::Unknown,
        top,
        rows: below - top,
        left: 2,
        last,
    })
}

/// A mark before the first row, and nothing before the others.
fn sigiled(grid: &Grid, top: u16, below: u16, left: u16) -> bool {
    let bare = |y: u16| (0..left).all(|x| grid.blank(x, y));
    marks(grid, 0, top) && grid.blank(1, top) && top < below && (top + 1..below).all(bare)
}

/// The text of the box with its caret, and the suggestion after it. `None`
/// when laying the text out again does not give this very screen.
fn read(grid: &Grid, caret: Caret, shape: &Shape) -> Option<(Line, Vec<Glyph>)> {
    let at = (
        caret.x.checked_sub(shape.left)?,
        caret.y.checked_sub(shape.top)?,
    );
    let mut rows: Vec<Vec<Glyph>> = Vec::new();
    for y in 0..shape.rows {
        rows.push(row(grid, shape, y, at));
    }
    let ghost = {
        let used = rows.last().map_or(0, |row| width(row));
        shape.ghost(grid, shape.left + used, shape.top + shape.rows - 1)
    };
    let mut glyphs: Vec<Glyph> = Vec::new();
    // The same with the first reading of every doubtful row end, and where
    // each of its glyphs stands on the screen.
    let mut plain: Vec<Glyph> = Vec::new();
    let mut places = Vec::new();
    let mut place = None;
    for (y, row) in (0..).zip(&rows) {
        if y > 0 {
            let fits = JOINTS.map(|symbol| {
                let (text, seen) = joined(&plain, &places, symbol, row, y);
                stands(&text, &seen, y, shape.manner)
            });
            let first = JOINTS.iter().zip(fits).find(|(_, fits)| *fits)?.0;
            (plain, places) = joined(&plain, &places, first, row, y);
            if fits.iter().filter(|fits| **fits).count() > 1 {
                glyphs.push(wrap::doubt(fits));
            } else {
                glyphs.extend(wrap::joint(first));
            }
        } else {
            (plain, places) = joined(&[], &[], "", row, y);
        }
        if y == at.1 {
            let mut x = 0;
            let offset = row.iter().take_while(|glyph| {
                x += u16::from(glyph.width);
                x <= at.0
            });
            place = Some(glyphs.len() + offset.count());
        }
        glyphs.extend(row.iter().cloned());
    }
    let mut line = Line {
        glyphs,
        ..Line::default()
    };
    line.caret = place?;
    line.mode = shape.mode(grid, shape.top);
    line.foreign = !line.glyphs.is_empty();
    let laid = shape.manner.rows(&line.glyphs)?;
    let same = laid.count == shape.rows && laid.carets.get(line.caret) == Some(&at);
    same.then_some((line, ghost))
}

type Seen = Vec<Option<(u16, u16)>>;

/// `before`, then `symbol`, then `row` as the row `y` of the screen.
fn joined(
    before: &[Glyph],
    seen: &[Option<(u16, u16)>],
    symbol: &str,
    row: &[Glyph],
    y: u16,
) -> (Vec<Glyph>, Seen) {
    let (mut text, mut places) = (before.to_vec(), seen.to_vec());
    if let Some(glyph) = wrap::joint(symbol) {
        text.push(glyph);
        places.push(None);
    }
    let mut x = 0;
    for glyph in row {
        text.push(glyph.clone());
        places.push(Some((x, y)));
        x += u16::from(glyph.width);
    }
    (text, places)
}

/// Whether `text` laid out has its letters where they were `seen`, on rows
/// up to `last`.
fn stands(text: &[Glyph], seen: &Seen, last: u16, manner: Manner) -> bool {
    let Some(laid) = wrap::certain(text, manner.rule, manner.width) else {
        return false;
    };
    let same = laid
        .glyphs
        .iter()
        .zip(seen)
        .all(|(laid, seen)| seen.is_none() || laid == seen);
    same && laid.carets.last().is_some_and(|end| end.1 == last)
}

fn width(row: &[Glyph]) -> u16 {
    row.iter().map(|glyph| u16::from(glyph.width)).sum()
}

/// One row's text: up to its last letter, or up to the caret behind it. A
/// placeholder or suggestion at the end of the row is no text.
fn row(grid: &Grid, shape: &Shape, y: u16, at: (u16, u16)) -> Vec<Glyph> {
    let screen = shape.top + y;
    let last = shape.left + shape.manner.width;
    let drawn = |x: u16| {
        matches!(grid.caret, Some(Caret { kind: CaretKind::Drawn(_), x: cx, y: cy, .. })
            if (cx, cy) == (x, screen))
    };
    let solid = |x: u16| {
        grid.slot(x, screen).is_some_and(|slot| {
            let covers = drawn(x)
                && grid
                    .slot(x + 1, screen)
                    .is_some_and(|next| !next.sym.blank() && faint(next.style));
            !slot.spacer && !slot.sym.blank() && !faint(slot.style) && !covers
        })
    };
    let end = (shape.left..=last).rev().find(|&x| solid(x));
    let mut glyphs = Vec::new();
    for x in shape.left..=last {
        let text = end.is_some_and(|end| x <= end) || (y == at.1 && x < shape.left + at.0);
        let Some(slot) = grid.slot(x, screen).filter(|_| text) else {
            break;
        };
        if slot.spacer {
            continue;
        }
        let symbol = if slot.sym.blank() {
            " "
        } else {
            slot.sym.as_str()
        };
        let style = if drawn(x) {
            crate::draw::under_caret(grid, slot.style)
        } else {
            slot.style
        };
        let mut glyph = Glyph::new(symbol, style, false);
        glyph.width = 1 + u8::from(grid.slot(x + 1, screen).is_some_and(|next| next.spacer));
        glyphs.push(glyph);
    }
    glyphs
}
