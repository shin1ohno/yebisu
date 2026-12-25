//! Values that a program broke itself, because it draws into a box, a column
//! or a pane. The terminal knows nothing of such a break; the rows only look
//! as if they belonged together.

use super::{
    page::{Page, is_frame},
    shape,
};
use std::ops::Range;
use unicode_width::UnicodeWidthChar;

/// Columns next to each other in which values are put together.
const MAX_LANES: usize = 64;

/// Text between two frames, or a frame and the edge of the screen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Piece {
    pub row: usize,
    /// Without the blanks around it; never empty.
    pub text: Range<usize>,
    /// The column of the frame before it, 0 for the edge.
    pub lane: usize,
    /// The column after its last character.
    end: usize,
    /// The column of the frame after it.
    frame: Option<usize>,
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
                end,
                frame: None,
            });
        }
        return;
    }
    let (mut lane, mut column) = (0, 0);
    let mut open: Option<Piece> = None;
    for (at, character) in text.char_indices() {
        let at = place.start + at;
        let width = character.width().unwrap_or(0);
        if is_frame(character) {
            if let Some(mut piece) = open.take() {
                piece.frame = Some(column);
                out.push(piece);
            }
            lane = column + width;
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
        Self {
            text: page.text[piece.text.clone()].to_owned(),
            parts: vec![(0, piece.text.clone())],
            full: Vec::new(),
        }
    }

    fn push(&mut self, page: &Page, piece: &Piece, full: bool) {
        self.parts.push((self.text.len(), piece.text.clone()));
        self.text.push_str(&page.text[piece.text.clone()]);
        self.full.push(full);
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
    shape::is_token_byte(byte) || b":@~%&?$!*#".contains(&byte)
}

fn starts(text: &str) -> &str {
    let end = text.bytes().take_while(|byte| is_value_byte(*byte)).count();
    &text[..end]
}

fn ends(text: &str) -> usize {
    text.bytes()
        .rev()
        .take_while(|byte| is_value_byte(*byte))
        .count()
}

/// Pieces of neighbouring rows in the same lane that could be one value.
pub(super) fn chains(page: &Page, pieces: &[Piece]) -> Vec<Chain> {
    let edges = edges(pieces);
    // Which piece goes on from which; few do.
    let mut links: Vec<(usize, usize, bool)> = Vec::new();
    let (mut above, mut at) = (0..0, 0);
    while let Some(first) = pieces.get(at) {
        let row = first.row;
        let same = pieces[at..].iter().take_while(|piece| piece.row == row);
        let now = at..at + same.count();
        for below in now.clone() {
            let lane = pieces[below].lane;
            let found = above
                .clone()
                .find(|above| pieces[*above].lane == lane && pieces[*above].row + 1 == row);
            if let Some(above) = found
                && let Some(full) = joins(page, &pieces[above], &pieces[below], edges[above])
            {
                links.push((above, below, full));
            }
        }
        at = now.end;
        above = now;
    }
    let mut chains: Vec<(usize, Chain)> = Vec::new();
    for (above, below, full) in links {
        // A chain ends at the row above or was finished before; the last ones
        // are the ones that can go on.
        let open = chains.iter_mut().rev().take(MAX_LANES);
        match open.into_iter().find(|(last, _)| *last == above) {
            Some((last, chain)) => {
                chain.push(page, &pieces[below], full);
                *last = below;
            }
            None => {
                let mut chain = Chain::new(page, &pieces[above]);
                chain.push(page, &pieces[below], full);
                chains.push((below, chain));
            }
        }
    }
    chains.into_iter().map(|(_, chain)| chain).collect()
}

/// Whether `below` can go on where `above` ends: `Some(true)` when `above`
/// reaches the edge of its column, `Some(false)` when only the look of the two
/// says so.
fn joins(page: &Page, above: &Piece, below: &Piece, edge: usize) -> Option<bool> {
    if page.rows[above.row].wraps {
        return None; // one line already
    }
    let tail = ends(&page.text[above.text.clone()]);
    let head = starts(&page.text[below.text.clone()]);
    if tail < 2 || head.is_empty() {
        return None;
    }
    let full = match above.frame {
        Some(frame) => above.end + 2 >= frame,
        // Without a frame every list looks like this; the next word has to
        // look like the rest of a value too.
        None => above.end + 1 >= edge && shape::is_no_word(head),
    };
    (full || shape::continues_random(head)).then_some(full)
}

/// For each piece the last column that its block of rows reaches. Rows without
/// a frame on the right are full when several end at the same column and none
/// goes further; a single long row proves nothing.
fn edges(pieces: &[Piece]) -> Vec<usize> {
    let mut edges = vec![usize::MAX; pieces.len()];
    // Lane, last row, widest end, and the pieces of the block.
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
        match blocks.iter().position(|block| block.0 == piece.lane) {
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
                blocks.push((piece.lane, piece.row, piece.end, vec![index]));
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
