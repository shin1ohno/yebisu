//! Places the lines of a page on the rows of its window.

use super::text::{After, Page, Place, Text};
use crate::{Style, line::Glyph, sym::Sym};

/// What a vi breaks a row after with `linebreak`.
const BREAKS: &str = " \t!@*-+;:,./?";

/// How a line longer than its row goes on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wrap {
    /// At the edge, in the middle of a word.
    Char,
    /// Before the word that does not fit; with `indent` under the line's own
    /// first character.
    Word { indent: bool },
    /// Not at all: the caret's own row slides sideways a page at a time.
    Slide,
    /// Not at all: the whole window slides after the caret.
    Side,
}

/// What the gutter left of the text shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Numbers {
    None,
    /// Each line's number.
    Absolute,
    /// The distance to the caret's line; there `own` shows its number.
    Relative {
        own: bool,
    },
}

/// Where a window stands on the screen and what is around its text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Area {
    pub(crate) left: u16,
    /// One past the last column and the last row.
    pub(crate) right: u16,
    pub(crate) top: u16,
    pub(crate) bottom: u16,
    /// Columns before the text.
    pub(crate) gutter: u16,
    /// One past the last digit of a line number, from `left`.
    pub(crate) digits: u16,
    pub(crate) numbers: Numbers,
}

impl Area {
    pub(crate) fn width(&self) -> u16 {
        (self.right - self.left).saturating_sub(self.gutter).max(1)
    }

    pub(crate) fn height(&self) -> u16 {
        self.bottom - self.top
    }

    pub(crate) fn contains(&self, x: u16, y: u16) -> bool {
        (self.left..self.right).contains(&x) && (self.top..self.bottom).contains(&y)
    }
}

/// The looks of what a window shows beside text.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Looks {
    /// The mark of a row behind the end of the file.
    pub(crate) filler: Option<(Sym, Style)>,
    pub(crate) number: Style,
    pub(crate) blank: Style,
    /// The sign for a blank at the end of a line.
    pub(crate) trail: Option<(Sym, Style)>,
}

/// One cell of a laid window. A wide glyph's second column has width 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Spot {
    pub(crate) sym: Sym,
    pub(crate) style: Style,
    pub(crate) width: u8,
    pub(crate) guess: bool,
    /// The program may show something else here (a sign, a greeting).
    pub(crate) loose: bool,
}

impl Spot {
    fn of(glyph: &Glyph) -> Self {
        Self {
            sym: glyph.sym.clone(),
            style: glyph.style,
            width: glyph.width,
            guess: glyph.guess,
            loose: false,
        }
    }

    fn blank(style: Style) -> Self {
        Self {
            sym: Sym::new(" "),
            style,
            width: 1,
            guess: false,
            loose: false,
        }
    }
}

/// A whole window as cells; `None` where nothing is known.
#[derive(Clone, Debug)]
pub(crate) struct Laid {
    pub(crate) area: Area,
    pub(crate) cells: Vec<Option<Spot>>,
    pub(crate) caret: (u16, u16),
    wrap: Wrap,
    /// The screen row each line of the page starts on, as far as it fits.
    pub(crate) starts: Vec<u16>,
}

impl Laid {
    /// Where a place of `page`, which this shows, stands on the screen.
    pub(crate) fn place(&self, page: &Page, at: Place) -> Option<(u16, u16)> {
        let line = page.lines.get(at.line)?;
        let width = self.area.width();
        let (x, row) = place(
            line,
            &spans(line, width, self.wrap),
            at.at,
            width,
            page.shift,
        );
        let y = self.starts.get(at.line)? + row;
        Some((self.area.left + self.area.gutter + x, y))
    }

    /// The cells of screen row `y`.
    pub(crate) fn row(&self, y: u16) -> &[Option<Spot>] {
        let width = usize::from(self.area.right - self.area.left);
        let from = usize::from(y.saturating_sub(self.area.top)) * width;
        self.cells.get(from..from + width).unwrap_or_default()
    }
}

/// One row of a line: its glyphs and the blanks before them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) from: usize,
    pub(crate) to: usize,
    pub(crate) indent: u16,
}

fn breaks(glyph: Option<&Glyph>) -> bool {
    glyph.is_some_and(|glyph| BREAKS.contains(glyph.sym.as_str()) || glyph.sym.blank())
}

/// The rows of a line in a window `width` columns wide.
pub(crate) fn spans(text: &Text, width: u16, wrap: Wrap) -> Vec<Span> {
    let glyphs = &text.glyphs;
    let mut rows = Vec::new();
    let (mut from, mut x, mut indent) = (0, 0_u16, 0_u16);
    let under = match wrap {
        Wrap::Word { indent: true } => {
            let columns = text.column(text.indent());
            u16::try_from(columns).unwrap_or(0).min(width / 2)
        }
        _ => 0,
    };
    if matches!(wrap, Wrap::Slide | Wrap::Side) {
        return vec![Span {
            from: 0,
            to: glyphs.len(),
            indent: 0,
        }];
    }
    let mut at = 0;
    while let Some(glyph) = glyphs.get(at) {
        let wide = u16::from(glyph.width);
        let full = x + wide > width;
        let word = matches!(wrap, Wrap::Word { .. })
            && at > from
            && breaks(glyphs.get(at - 1))
            && !breaks(Some(glyph))
            && x + chunk(glyphs, at) > width
            && x > indent;
        if (full || word) && at > from {
            rows.push(Span {
                from,
                to: at,
                indent,
            });
            (from, indent) = (at, under);
            x = under;
        }
        x += wide;
        at += 1;
    }
    rows.push(Span {
        from,
        to: glyphs.len(),
        indent,
    });
    rows
}

/// Columns of the word at `at` with the blanks and marks after it: a vi
/// moves all of it down when it does not fit.
pub(crate) fn chunk(glyphs: &[Glyph], at: usize) -> u16 {
    let mut columns = 0;
    let mut broken = false;
    for glyph in glyphs.iter().skip(at) {
        let mark = breaks(Some(glyph));
        if broken && !mark {
            break;
        }
        broken |= mark;
        columns += u16::from(glyph.width);
    }
    columns
}

/// The first column shown of a row that slides, for a caret in `column`.
pub(crate) fn slide(column: usize, width: u16) -> usize {
    let width = usize::from(width);
    if column == 0 || column + 2 < width || width <= 8 {
        return 0;
    }
    column - 6 - (column - 6) % (width - 8)
}

/// Rows that line `index` takes in the window.
fn height(page: &Page, index: usize, area: &Area, wrap: Wrap) -> usize {
    page.lines
        .get(index)
        .filter(|line| line.known)
        .map_or(1, |line| spans(line, area.width(), wrap).len())
}

/// The first column shown so that the caret is in the window.
fn sideways(page: &Page, width: usize, leaps: bool) -> usize {
    let column = page.line().map_or(0, |line| line.column(page.caret.at));
    if column < page.shift {
        return if leaps {
            column.saturating_sub(width / 2)
        } else {
            column
        };
    }
    if column < page.shift + width {
        return page.shift;
    }
    if leaps {
        column - width / 2
    } else {
        column + 1 - width
    }
}

/// The caret stands behind a full row, on the start of the next one.
fn spills(page: &Page, area: &Area, wrap: Wrap) -> bool {
    page.line().is_some_and(|line| {
        let width = area.width();
        let spans = spans(line, width, wrap);
        page.caret.at == line.len()
            && usize::from(place(line, &spans, page.caret.at, width, 0).1) >= spans.len()
    })
}

/// Moves the window so that the caret's line and `margin` rows after it are
/// inside; with `spill` also the row the caret stands on behind a full one.
/// Returns how many lines went by, upwards positive.
pub(crate) fn follow(
    page: &mut Page,
    area: &Area,
    wrap: Wrap,
    margin: usize,
    spill: bool,
    leaps: bool,
) -> isize {
    if !std::mem::take(&mut page.follow) {
        return 0;
    }
    if wrap == Wrap::Side {
        page.shift = sideways(page, usize::from(area.width()), leaps);
    }
    let rows = usize::from(area.height());
    let mut gone = 0;
    let below = match page.after {
        After::End => margin.min(page.lines.len() - 1 - page.caret.line.min(page.lines.len() - 1)),
        After::More => margin,
    };
    let below = below.min(rows.saturating_sub(1) / 2);
    let heights: Vec<usize> = (0..page.lines.len())
        .map(|index| height(page, index, area, wrap))
        .collect();
    let mut used: usize = heights.iter().take(page.caret.line + 1).sum::<usize>()
        + (page.caret.line + 1..=page.caret.line + below)
            .map(|index| heights.get(index).copied().unwrap_or(1))
            .sum::<usize>();
    if spill && spills(page, area, wrap) {
        used += 1;
    }
    let mut first = 0;
    while used > rows && first < page.caret.line {
        used -= heights.get(first).copied().unwrap_or(1);
        first += 1;
        gone += 1;
    }
    if first > 0 {
        page.lines.drain(..first);
        page.caret.line -= first;
        page.top = false;
        page.number = page
            .number
            .and_then(|number| number.checked_add(u32::try_from(first).ok()?));
    }
    // Lines far below the window are forgotten: they are out of sight.
    let mut seen = 0;
    for index in 0..page.lines.len() {
        if seen >= rows && index > page.caret.line {
            page.lines.truncate(index);
            page.after = After::More;
            break;
        }
        seen += height(page, index, area, wrap);
    }
    gone
}

/// Draws the page into its window.
pub(crate) fn lay(page: &Page, area: &Area, wrap: Wrap, looks: &Looks) -> Laid {
    let mut canvas = Canvas {
        cells: vec![None; usize::from(area.right - area.left) * usize::from(area.height())],
        area: *area,
        looks,
    };
    let (width, rows) = (area.width(), area.height());
    let mut caret = (area.left + area.gutter, area.top);
    let mut starts = Vec::with_capacity(page.lines.len());
    let mut y = 0;
    let mut whole = true;
    for (index, line) in page.lines.iter().enumerate() {
        let here = index == page.caret.line;
        if y >= rows {
            whole = false;
            break;
        }
        if !line.known {
            starts.push(area.top + y);
            y += 1;
            continue;
        }
        let spans = spans(line, width, wrap);
        let tall = u16::try_from(spans.len()).unwrap_or(rows);
        if y + tall > rows && !here {
            // Editors differ in what they show of a line that does not fit.
            whole = false;
            break;
        }
        starts.push(area.top + y);
        canvas.number(page, index, y);
        let skip = match wrap {
            Wrap::Slide if here => slide(line.column(page.caret.at), width),
            Wrap::Side => page.shift,
            _ => 0,
        };
        for (row, span) in spans.iter().enumerate() {
            let y = y + u16::try_from(row).unwrap_or(0);
            if y >= rows {
                break;
            }
            if row > 0 {
                canvas.margin(y);
            }
            canvas.text(line, *span, y, skip, wrap == Wrap::Slide);
        }
        if here {
            caret = place(line, &spans, page.caret.at, width, skip);
            caret.0 += area.left + area.gutter;
            // Behind a full last row the caret stands below the window.
            caret.1 = (caret.1 + y).min(rows) + area.top;
        }
        y += tall;
    }
    if whole && page.after == After::End {
        for y in y..rows {
            canvas.filler(y);
        }
    }
    Laid {
        area: *area,
        cells: canvas.cells,
        caret,
        wrap,
        starts,
    }
}

/// Column and row of the caret within its line. At the end of a full row it
/// stands at the start of the next one.
fn place(line: &Text, spans: &[Span], at: usize, width: u16, skip: usize) -> (u16, u16) {
    let row = spans
        .iter()
        .rposition(|span| span.from <= at)
        .unwrap_or_default();
    let Some(span) = spans.get(row) else {
        return (0, 0);
    };
    let before = if span.from == 0 {
        0
    } else {
        line.column(span.from)
    };
    let x = line.column(at) - before;
    let x = u16::try_from(x.saturating_sub(skip)).unwrap_or(u16::MAX);
    let x = x.saturating_add(span.indent);
    let row = u16::try_from(row).unwrap_or(0);
    if x >= width { (0, row + 1) } else { (x, row) }
}

struct Canvas<'a> {
    cells: Vec<Option<Spot>>,
    area: Area,
    looks: &'a Looks,
}

impl Canvas<'_> {
    fn put(&mut self, x: u16, y: u16, spot: Spot) {
        let width = self.area.right - self.area.left;
        if x < width
            && let Some(cell) = self
                .cells
                .get_mut(usize::from(y) * usize::from(width) + usize::from(x))
        {
            *cell = Some(spot);
        }
    }

    fn text(&mut self, line: &Text, span: Span, y: u16, skip: usize, marks: bool) {
        let (gutter, width) = (self.area.gutter, self.area.width());
        let unseen = u16::try_from(line.lead.saturating_sub(skip)).unwrap_or(u16::MAX);
        for x in unseen.min(width)..width {
            // What a cut line has further right was never seen.
            if !line.cut {
                self.put(gutter + x, y, Spot::blank(self.looks.blank));
            }
        }
        let mut column = if span.from == 0 { line.lead } else { 0 };
        let blanks = line
            .glyphs
            .iter()
            .rev()
            .take_while(|glyph| glyph.sym.blank())
            .count();
        let shown = line.len() - blanks;
        let glyphs = line.glyphs.get(span.from..span.to).unwrap_or_default();
        for (at, glyph) in glyphs.iter().enumerate() {
            let wide = usize::from(glyph.width);
            if !marks && column < skip && column + wide > skip {
                // Half of a wide character is left of the window.
                self.put(gutter, y, self.edge("<"));
            }
            if column >= skip {
                let x = u16::try_from(column.saturating_sub(skip)).unwrap_or(u16::MAX);
                let x = x.saturating_add(span.indent);
                if x + u16::from(glyph.width) <= width {
                    let mut spot = Spot::of(glyph);
                    if let Some((sym, style)) = &self.looks.trail
                        && span.from + at >= shown
                    {
                        (spot.sym, spot.style) = (sym.clone(), *style);
                    }
                    self.put(gutter + x, y, spot);
                    if wide == 2 {
                        let mut second = Spot::blank(glyph.style);
                        second.width = 0;
                        self.put(gutter + x + 1, y, second);
                    }
                }
            }
            column += wide;
        }
        if !marks {
            return;
        }
        // The other half of a wide character under a mark becomes a bracket.
        if skip > 0 {
            if self.width(gutter, y) == Some(2) {
                self.put(gutter + 1, y, self.edge("]"));
            }
            self.put(gutter, y, self.edge("<"));
        }
        let shown = usize::from(width);
        if column > skip + shown || line.cut && column >= skip + shown {
            if self.width(gutter + width - 1, y) == Some(0) {
                self.put(gutter + width - 2, y, self.edge("["));
            }
            self.put(gutter + width - 1, y, self.edge(">"));
        }
    }

    fn width(&self, x: u16, y: u16) -> Option<u8> {
        let width = usize::from(self.area.right - self.area.left);
        let at = usize::from(y) * width + usize::from(x);
        self.cells.get(at)?.as_ref().map(|spot| spot.width)
    }

    /// The mark nano sets where a row goes on out of sight.
    fn edge(&self, mark: &str) -> Spot {
        let mut style = self.looks.blank;
        style.modifier |= Style::REVERSED;
        Spot {
            sym: Sym::new(mark),
            ..Spot::blank(style)
        }
    }

    /// The gutter of a row that goes on with the line above.
    fn margin(&mut self, y: u16) {
        self.signs(y);
        for x in self.area.digits.saturating_sub(3)..self.area.gutter {
            self.put(x, y, Spot::blank(self.looks.number));
        }
    }

    /// The columns before the numbers, where marks and errors are shown.
    fn signs(&mut self, y: u16) {
        for x in 0..self.area.digits.saturating_sub(3) {
            let mut spot = Spot::blank(self.looks.number);
            spot.loose = true;
            self.put(x, y, spot);
        }
    }

    fn number(&mut self, page: &Page, index: usize, y: u16) {
        let own = |page: &Page| {
            page.number
                .and_then(|first| first.checked_add(u32::try_from(index).ok()?))
        };
        let away = index.abs_diff(page.caret.line);
        let (text, left) = match self.area.numbers {
            Numbers::None => return,
            Numbers::Relative { own: shown } if away == 0 => {
                if shown {
                    let Some(number) = own(page) else { return };
                    (number.to_string(), true)
                } else {
                    ("0".to_owned(), false)
                }
            }
            Numbers::Relative { .. } => (away.to_string(), false),
            Numbers::Absolute => {
                let Some(number) = own(page) else { return };
                (number.to_string(), false)
            }
        };
        self.signs(y);
        let digits = self.area.digits;
        let columns = u16::try_from(text.len()).unwrap_or(0);
        // The narrowest number column has three digits.
        let from = digits.saturating_sub(columns.max(3));
        let start = if left {
            from
        } else {
            digits.saturating_sub(columns)
        };
        for x in from..self.area.gutter {
            let symbol = x
                .checked_sub(start)
                .and_then(|at| text.get(usize::from(at)..usize::from(at) + 1))
                .unwrap_or(" ");
            self.put(
                x,
                y,
                Spot {
                    sym: Sym::new(symbol),
                    ..Spot::blank(self.looks.number)
                },
            );
        }
    }

    fn filler(&mut self, y: u16) {
        let Some((sym, style)) = &self.looks.filler else {
            return;
        };
        // vim greets on these rows when it opens no file.
        for x in 0..self.area.right - self.area.left {
            let mut spot = Spot::blank(self.looks.blank);
            spot.loose = true;
            self.put(x, y, spot);
        }
        self.put(
            0,
            y,
            Spot {
                sym: sym.clone(),
                ..Spot::blank(*style)
            },
        );
    }
}
