//! Values that a program broke itself, because it draws into a box, a column
//! or a pane. The terminal knows nothing of such a break; the rows only look
//! as if they belonged together.

use super::{
    page::{Page, is_drawn_frame, is_frame},
    shape,
};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

/// Columns next to each other in which values are put together.
const MAX_LANES: usize = 64;

/// Columns that a character takes; most are ASCII.
fn width_of(character: char) -> usize {
    match character {
        ' '..='~' => 1,
        _ => character.width().unwrap_or(0),
    }
}

/// Text between two frames, or a frame and the edge of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Piece {
    pub row: usize,
    /// Without the blanks around it; never empty.
    pub text: Range<usize>,
    /// The column of the frame before it, 0 for the edge.
    pub lane: usize,
    /// The same, bars not counted: they can be pipes.
    outer: usize,
    /// No bar stands between it and the last drawn frame, or the next one.
    first: bool,
    last: bool,
    /// The column after its last character.
    end: usize,
    /// The column of the frame after it.
    frame: Option<usize>,
}

/// Columns at which the rows above and below have a frame or a corner of one: a
/// bar there is a frame too, and not a pipe.
fn frames_near(page: &Page, row: usize) -> Vec<usize> {
    let mut columns = Vec::new();
    for near in [row.checked_sub(1), Some(row + 1)].into_iter().flatten() {
        let text = page
            .rows
            .get(near)
            .map_or("", |row| &page.text[row.range()]);
        let mut column = 0;
        for character in text.chars() {
            let corner = matches!(character, '+' | '\u{2500}'..='\u{257f}');
            if corner || is_frame(character) {
                columns.push(column);
            }
            column += width_of(character);
        }
    }
    columns.sort_unstable();
    columns
}

/// The ASCII at the start of `text` up to a bar: a column for each byte.
fn plain(text: &str) -> &str {
    let is_plain = |byte: &u8| matches!(byte, b' '..=b'~') && *byte != b'|';
    let end = text.bytes().position(|byte| !is_plain(&byte));
    &text[..end.unwrap_or(text.len())]
}

/// The pieces of one row, left to right.
pub(super) fn pieces(page: &Page, row: usize, out: &mut Vec<Piece>) {
    let Some(place) = page.rows.get(row) else {
        return;
    };
    let text = &page.text[place.range()];
    if text.is_ascii() && !text.contains('|') {
        // Nearly every row: one piece.
        let shown = text.trim_ascii_start();
        let start = text.len() - shown.len();
        let end = start + shown.trim_ascii_end().len();
        if start < end {
            out.push(Piece {
                row,
                text: place.start + start..place.start + end,
                lane: 0,
                outer: 0,
                first: true,
                last: true,
                end,
                frame: None,
            });
        }
        return;
    }
    let bars = if text.contains('|') {
        frames_near(page, row)
    } else {
        Vec::new()
    };
    let (mut lane, mut outer, mut column) = (0, 0, 0);
    let mut open: Option<Piece> = None;
    let mut from = 0;
    while let Some(character) = text[from..].chars().next() {
        let at = place.start + from;
        let plain = plain(&text[from..]);
        if !plain.is_empty() {
            let shown = plain.trim_start_matches(' ');
            let blanks = plain.len() - shown.len();
            let shown = shown.trim_end_matches(' ').len();
            if shown > 0 {
                let piece = open.get_or_insert_with(|| Piece {
                    row,
                    text: at + blanks..at,
                    lane,
                    outer,
                    first: lane == outer,
                    last: true,
                    end: 0,
                    frame: None,
                });
                piece.text.end = at + blanks + shown;
                piece.end = column + blanks + shown;
            }
            column += plain.len();
            from += plain.len();
            continue;
        }
        from += character.len_utf8();
        let width = width_of(character);
        let drawn = is_drawn_frame(character);
        if drawn || (character == '|' && bars.binary_search(&column).is_ok()) {
            if let Some(mut piece) = open.take() {
                piece.frame = Some(column);
                piece.last = drawn;
                out.push(piece);
            }
            lane = column + width;
            if drawn {
                outer = lane;
            }
        } else if !character.is_whitespace() {
            let end = at + character.len_utf8();
            match &mut open {
                Some(piece) => {
                    piece.text.end = end;
                    piece.end = column + width;
                }
                None => {
                    open = Some(Piece {
                        row,
                        text: at..end,
                        lane,
                        outer,
                        first: lane == outer,
                        last: true,
                        end: column + width,
                        frame: None,
                    });
                }
            }
        }
        column += width;
    }
    out.extend(open);
}

/// The one piece of a row without any frame, for whoever does not ask where it
/// ends. `None` if the row is blank or has frames.
fn unframed(page: &Page, row: usize) -> Option<Piece> {
    let place = page.rows.get(row)?;
    let text = &page.text[place.range()];
    let shown = text.trim_start();
    if shown.is_empty() || (place.framed && text.contains(is_frame)) {
        return None;
    }
    let start = place.start + text.len() - shown.len();
    Some(Piece {
        row,
        text: start..start + shown.trim_end().len(),
        lane: 0,
        outer: 0,
        first: true,
        last: true,
        end: 0,
        frame: None,
    })
}

/// A piece of a row as a person sees it: what frames or wide gaps separate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Cell {
    /// Bytes of the row, without the blanks around them.
    pub bytes: Range<usize>,
    /// Columns.
    pub start: usize,
    pub end: usize,
    /// Nothing else stands between it and the next frame.
    pub last: bool,
}

/// The cells of the text of one row.
pub(super) fn cells(text: &str) -> Vec<Cell> {
    let mut cells: Vec<Cell> = Vec::new();
    let (mut column, mut blanks) = (0, 2);
    let mut from = 0;
    while let Some(character) = text[from..].chars().next() {
        let at = from;
        if character == ' ' {
            // Wide gaps are what makes a table.
            let gap = text.as_bytes()[from..].iter();
            let gap = gap.take_while(|byte| **byte == b' ').count();
            blanks += gap;
            column += gap;
            from += gap;
            continue;
        }
        // A word of ASCII in one go.
        let word = text.as_bytes()[from..].iter();
        let word = word.take_while(|byte| matches!(byte, b'!'..=b'~') && **byte != b'|');
        let word = word.count();
        let length = word.max(character.len_utf8());
        let width = if word > 0 { word } else { width_of(character) };
        from += length;
        if is_frame(character) {
            blanks = 2;
        } else if character.is_whitespace() {
            blanks += width;
        } else {
            let end = at + length;
            match cells.last_mut() {
                Some(cell) if blanks < 2 => {
                    cell.bytes.end = end;
                    cell.end = column + width;
                }
                last => {
                    if let Some(last) = last {
                        last.last = text[last.bytes.end..at].contains(is_frame);
                    }
                    cells.push(Cell {
                        bytes: at..end,
                        start: column,
                        end: column + width,
                        last: true,
                    });
                }
            }
            blanks = 0;
        }
        column += width;
    }
    cells
}

/// Columns that only blanks separate: where text begins again after a gap in
/// two of `rows` that follow each other, both are cut there.
pub(super) fn columns(page: &Page, rows: Range<usize>) -> Vec<Piece> {
    let mut out: Vec<Piece> = Vec::new();
    // From one row above the first one to one below the last one.
    let from = rows.start.saturating_sub(1);
    let gaps = page.rows.iter().take(rows.end + 2).skip(from);
    let gaps: Vec<bool> = gaps
        .map(|row| page.text[row.range()].trim().contains("  "))
        .collect();
    if !gaps.windows(2).any(|pair| pair[0] && pair[1]) {
        return out; // nothing to be parted from
    }
    let has_gap = |row: usize| {
        let gap = row.checked_sub(from).and_then(|at| gaps.get(at));
        gap.copied().unwrap_or(false)
    };
    let cells_of = |row: usize| {
        let near = has_gap(row) && (has_gap(row + 1) || (row > 0 && has_gap(row - 1)));
        let place = page.rows.get(row).filter(|_| near);
        place.map_or_else(Vec::new, |place| cells(&page.text[place.range()]))
    };
    let (mut above, mut now): (Vec<Cell>, Vec<Cell>) = (Vec::new(), cells_of(rows.start));
    for (row, place) in page.rows.iter().enumerate().take(rows.end).skip(rows.start) {
        let below = cells_of(row + 1);
        let is_edge = |column: usize| {
            [&above, &below]
                .into_iter()
                .any(|cells: &Vec<Cell>| cells.iter().skip(1).any(|cell| cell.start == column))
        };
        let mut lane = 0;
        let from = out.len();
        for (index, cell) in now.iter().enumerate() {
            let cut = index > 0 && is_edge(cell.start);
            if cut {
                lane = cell.start;
            }
            let bytes = place.start + cell.bytes.start..place.start + cell.bytes.end;
            match out.last_mut() {
                Some(piece) if !cut && piece.row == row => {
                    piece.text.end = bytes.end;
                    piece.end = cell.end;
                }
                last => {
                    if let Some(piece) = last.filter(|piece| piece.row == row) {
                        // The gap is as good as a frame.
                        piece.frame = Some(cell.start - 1);
                    }
                    out.push(Piece {
                        row,
                        text: bytes,
                        lane,
                        outer: lane,
                        first: true,
                        last: true,
                        end: cell.end,
                        frame: None,
                    });
                }
            }
        }
        if out.len() == from + 1 {
            out.pop(); // not cut
        }
        above = now;
        now = below;
    }
    out
}

/// Pieces that may be one text, and the text.
pub(super) struct Chain {
    pub text: String,
    /// Where each piece begins in the text and in the page.
    parts: Vec<(usize, Range<usize>)>,
    /// Whether each piece fills its column up to where the next one goes on.
    full: Vec<bool>,
}

impl Chain {
    fn new(page: &Page, piece: &Piece) -> Self {
        let part = piece.text.start..core(page, piece).0;
        Self {
            text: page.text[part.clone()].to_owned(),
            parts: vec![(0, part)],
            full: Vec::new(),
        }
    }

    fn push(&mut self, page: &Page, piece: &Piece, link: Link) {
        let start = piece.text.start + link.skip;
        let part = start..core(page, piece).0.max(start);
        self.parts.push((self.text.len(), part.clone()));
        self.text.push_str(&page.text[part]);
        self.full.push(link.full);
    }

    /// Whether `places` after the first one are whole parts: nothing else is in
    /// their cells.
    pub fn is_whole(&self, places: &[Range<usize>]) -> bool {
        let rest = places.get(1..).unwrap_or_default();
        let mut rest = rest.iter();
        rest.all(|place| self.parts.iter().any(|(_, part)| part == place))
    }

    /// Whether `range` of the text lies in more than one piece, and if so,
    /// whether all of the breaks in it are at full pieces.
    pub fn crosses(&self, range: &Range<usize>) -> Option<bool> {
        let mut breaks = self
            .parts
            .iter()
            .skip(1)
            .zip(&self.full)
            .filter(|((at, _), _)| range.start < *at && *at < range.end)
            .peekable();
        breaks.peek()?;
        Some(breaks.all(|(_, full)| *full))
    }

    /// `range` of the text in the page.
    pub fn in_page(&self, range: &Range<usize>) -> Vec<Range<usize>> {
        self.parts
            .iter()
            .filter_map(|(at, part)| {
                let from = range.start.max(*at) - at;
                let to = range.end.min(at + part.len()).checked_sub(*at)?;
                (from < to).then(|| part.start + from..part.start + to)
            })
            .collect()
    }
}

/// Bytes a token can have, or a web address with a password in it.
fn is_value_byte(byte: u8) -> bool {
    let sign = |byte| matches!(byte, b':' | b'@' | b'~' | b'%' | b'&' | b'?' | b'$');
    shape::is_token_byte(byte) || sign(byte) || matches!(byte, b'!' | b'*' | b'#')
}

/// The start of `text` that can be the rest of a value, or enough of it to see
/// what it looks like.
fn starts(text: &str) -> &str {
    let bytes = text.bytes().take(MAX_HEAD);
    &text[..bytes.take_while(|byte| is_value_byte(*byte)).count()]
}

/// Whether the last two characters of `text` can be part of a value.
fn ends(text: &str) -> bool {
    let mut last = text.bytes().rev();
    last.next().is_some_and(is_value_byte) && last.next().is_some_and(is_value_byte)
}

/// Characters of a row that tell a random value from words.
const MAX_HEAD: usize = 48;
/// Letters that can be the rest of a value where only the ends of the rows say
/// that they belong together.
const MIN_REST: usize = 4;

/// How a piece goes on in the row below.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Link {
    /// Bytes of the lower piece that only mark the row.
    skip: usize,
    /// The upper piece reaches the edge of its column.
    full: bool,
}

/// Pieces of neighbouring rows in the same lane that could be one value. `may`
/// says of which rows a value could go on from the one above.
pub(super) fn chains(page: &Page, pieces: &[Piece], may: impl Fn(usize) -> bool) -> Vec<Chain> {
    // Most of the time none could, whatever the edges were.
    if links(page, pieces, &may, |_| 0).is_empty() {
        return Vec::new();
    }
    let edges = edges(pieces);
    let mut chains: Vec<(usize, Chain)> = Vec::new();
    for (above, below, link) in links(page, pieces, &may, |piece| edges[piece]) {
        // A chain ends at the row above or was finished before; the last ones
        // are the ones that can go on.
        let open = chains.iter_mut().rev().take(MAX_LANES);
        match open.into_iter().find(|(last, _)| *last == above) {
            Some((last, chain)) => {
                chain.push(page, &pieces[below], link);
                *last = below;
            }
            None => {
                let mut chain = Chain::new(page, &pieces[above]);
                chain.push(page, &pieces[below], link);
                chains.push((below, chain));
            }
        }
    }
    chains.into_iter().map(|(_, chain)| chain).collect()
}

/// Which piece goes on from which, where `edge` is the last column of each.
fn links(
    page: &Page,
    pieces: &[Piece],
    may: impl Fn(usize) -> bool,
    edge: impl Fn(usize) -> usize,
) -> Vec<(usize, usize, Link)> {
    let mut links: Vec<(usize, usize, Link)> = Vec::new();
    let (mut above, mut at) = (0..0, 0);
    while let Some(first) = pieces.get(at) {
        let row = first.row;
        let same = pieces[at..].iter().take_while(|piece| piece.row == row);
        let now = at..at + same.count();
        if above
            .clone()
            .next()
            .is_some_and(|above| pieces[above].row + 1 == row)
            && may(row)
        {
            for below in now.clone() {
                let piece = &pieces[below];
                let mut near = above.clone().filter(|above| {
                    let above = &pieces[*above];
                    // What stands behind a pipe goes on at the edge of the pane.
                    let behind = piece.first && above.last && above.lane != above.outer;
                    // Bars that do not stand below each other are pipes.
                    let inside = above.last || above.frame == piece.frame;
                    (above.lane == piece.lane && inside) || (behind && above.outer == piece.outer)
                });
                links.extend(near.find_map(|above| {
                    let link = joins(page, &pieces[above], piece, edge(above))?;
                    Some((above, below, link))
                }));
            }
        }
        at = now.end;
        above = now;
    }
    links
}

/// Looks at rows that follow each other, one pair after another.
#[derive(Default)]
pub(super) struct Pairs {
    /// The pieces of the last lower row, which is the next upper one.
    row: Option<usize>,
    above: Vec<Piece>,
    below: Vec<Piece>,
}

impl Pairs {
    /// Whether a value could go on from `row` to the next one if their column
    /// ended wherever that helps. If not, no chain has both.
    pub fn may_join(&mut self, page: &Page, row: usize) -> bool {
        let is_blank = |row: usize| {
            let place = page.rows.get(row);
            place.is_none_or(|place| page.text[place.range()].trim_start().is_empty())
        };
        if is_blank(row) || is_blank(row + 1) {
            return false;
        }
        if let (Some(above), Some(below)) = (unframed(page, row), unframed(page, row + 1)) {
            return joins(page, &above, &below, 0).is_some();
        }
        if self.row != Some(row) {
            self.above.clear();
            pieces(page, row, &mut self.above);
        }
        self.below.clear();
        pieces(page, row + 1, &mut self.below);
        let mut above = self.above.iter();
        let may = above.any(|above| {
            let mut below = self.below.iter();
            below.any(|below| joins(page, above, below, 0).is_some())
        });
        std::mem::swap(&mut self.above, &mut self.below);
        self.row = Some(row + 1);
        may
    }
}

/// Signs that programs put around the rows of one text: a comment's `#`, the
/// `+` of a difference, an arrow, the stars of a drawn box.
fn is_marker(word: &str) -> bool {
    let mut characters = word.chars();
    characters.clone().count() <= 3 && characters.all(|c| !c.is_alphanumeric())
}

const QUOTES: [char; 3] = ['"', '\'', '`'];

/// What the end of a row says about the next one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Silent,
    /// A backslash: the line goes on.
    Line,
    /// `" +`: another string follows.
    Quote,
}

/// Where the text of a piece ends without the signs around it, and what they
/// say.
fn core(page: &Page, piece: &Piece) -> (usize, End) {
    let mut text = &page.text[piece.text.clone()];
    let mut end = End::Silent;
    if let Some((rest, last)) = text.rsplit_once(' ')
        && is_marker(last)
        && !last.contains(QUOTES)
    {
        text = rest.trim_end();
        if last == "\\" {
            end = End::Line;
        } else if text.ends_with(QUOTES) && matches!(last, "+" | "." | "..") {
            end = End::Quote;
        }
    }
    if let Some(rest) = text.strip_suffix('\\') {
        (text, end) = (rest, End::Line);
    }
    (piece.text.start + text.trim_end_matches(QUOTES).len(), end)
}

/// Bytes at the start of `below` that say nothing but what kind of row it is:
/// the same words as in `above`, digits aside, or a marker.
fn mark(above: &str, below: &str) -> usize {
    let same = |(one, other): &(char, (usize, char))| {
        *one == other.1 || (one.is_ascii_digit() && other.1.is_ascii_digit())
    };
    let common = above.chars().zip(below.char_indices()).take_while(same);
    let mut skip = common
        .filter(|(_, (_, character))| *character == ' ')
        .map(|(_, (at, _))| at + 1)
        .last()
        .unwrap_or(0);
    if let Some((first, _)) = below[skip..].split_once(' ')
        && !first.is_empty()
        && is_marker(first)
    {
        skip += first.len();
    }
    skip + below[skip..].len() - below[skip..].trim_start().len()
}

/// Whether and how `below` can go on where `above` ends: `full` when `above`
/// reaches the edge of its column, otherwise only the look of the two says so.
fn joins(page: &Page, above: &Piece, below: &Piece, edge: usize) -> Option<Link> {
    if page.rows[above.row].wraps {
        return None; // one line already
    }
    let (end, says) = core(page, above);
    let upper = &page.text[above.text.start..end.max(above.text.start)];
    if !ends(upper) {
        return None;
    }
    let lower = &page.text[below.text.clone()];
    let link = |skip: usize| {
        let rest = &lower[skip..];
        let inner = rest.trim_start_matches(QUOTES);
        let goes_on = match says {
            End::Silent => false,
            End::Line => true,
            End::Quote => inner.len() < rest.len(),
        };
        let skip = if goes_on {
            lower.len() - inner.len()
        } else {
            skip
        };
        let head = starts(&lower[skip..]);
        let full = goes_on
            || match above.frame {
                Some(frame) => above.end + 2 >= frame,
                // Without a frame every list looks like this; the next word has
                // to look like the rest of a value too.
                None => above.end + 1 >= edge && head.len() >= MIN_REST && shape::is_no_word(head),
            };
        let goes_on = !head.is_empty() && (full || shape::continues_random(head));
        goes_on.then_some(Link { skip, full })
    };
    let skip = mark(upper, lower);
    link(skip).or_else(|| link(0).filter(|_| skip > 0))
}

/// For each piece the last column that its block of rows reaches. Rows without
/// a frame on the right are full when several end at the same column and none
/// goes further; a single long row proves nothing.
fn edges(pieces: &[Piece]) -> Vec<usize> {
    let mut edges = vec![usize::MAX; pieces.len()];
    // Place, last row, widest end, and the pieces of the block.
    let mut blocks: Vec<(usize, usize, usize, Vec<usize>)> = Vec::new();
    let close = |(_, _, widest, members): (usize, usize, usize, Vec<usize>),
                 edges: &mut [usize]| {
        let reach = |member: &&usize| pieces[**member].end + 1 >= widest;
        if members.iter().filter(reach).count() < 2 {
            return;
        }
        for member in members {
            edges[member] = widest;
        }
    };
    for (index, piece) in pieces.iter().enumerate() {
        if piece.frame.is_some() {
            continue;
        }
        match blocks.iter().position(|block| block.0 == piece.outer) {
            Some(at) if blocks[at].1 + 1 == piece.row => {
                let block = &mut blocks[at];
                block.1 = piece.row;
                block.2 = block.2.max(piece.end);
                block.3.push(index);
            }
            found => {
                if let Some(at) = found {
                    close(blocks.swap_remove(at), &mut edges);
                }
                blocks.push((piece.outer, piece.row, piece.end, vec![index]));
            }
        }
    }
    for block in blocks {
        close(block, &mut edges);
    }
    edges
}

#[cfg(test)]
#[path = "boxes_tests.rs"]
mod tests;
