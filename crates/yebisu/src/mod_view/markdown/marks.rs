//! The mod's highlights, such as what its find field matched. A range counts
//! UTF-16 units of the text as it is drawn and copied, markup left out: each
//! block ends with a line break, cells of one table row with a space.
use super::Piece;

/// The most highlights one text takes, and the most places they are put.
const MARKS: usize = 1_000;
const PLACES: usize = 4_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Mark {
    pub(crate) start: usize,
    pub(crate) end: usize,
    /// 0xRRGGBBAA.
    pub(crate) color: u32,
}

/// A place in the document: a piece and a byte in its text.
type Spot = (usize, usize);

pub(super) fn put(pieces: &mut [Piece], marks: &[Mark]) {
    let marks: Vec<&Mark> = marks
        .iter()
        .filter(|mark| mark.start < mark.end)
        .take(MARKS)
        .collect();
    let mut edges: Vec<usize> = marks.iter().flat_map(|m| [m.start, m.end]).collect();
    edges.sort_unstable();
    edges.dedup();
    let spots = spots(pieces, &edges);
    let spot = |edge: usize| {
        let at = edges.binary_search(&edge).ok()?;
        spots.get(at).copied()
    };
    let mut places: Vec<(usize, usize, usize, u32)> = Vec::new();
    for mark in marks {
        let Some(from) = spot(mark.start) else {
            continue;
        };
        // An end past the text is the end of the text.
        let to = spot(mark.end).unwrap_or((pieces.len(), 0));
        for index in from.0..=to.0 {
            let Some(piece) = pieces.get(index) else {
                break;
            };
            let start = if index == from.0 { from.1 } else { 0 };
            let end = if index == to.0 {
                to.1
            } else {
                piece.text.len()
            };
            if places.len() == PLACES {
                break;
            }
            if start < end {
                places.push((index, start, end, mark.color));
            }
        }
    }
    // Of two highlights the later one is on top.
    places.sort_by_key(|place| place.0);
    for group in places.chunk_by(|a, b| a.0 == b.0) {
        if let Some(piece) = group.first().and_then(|first| pieces.get_mut(first.0)) {
            paint(piece, group);
        }
    }
}

/// Where each of the ascending UTF-16 `edges` is; those past the end are
/// left out. One walk over the text, however many edges there are.
fn spots(pieces: &[Piece], edges: &[usize]) -> Vec<Spot> {
    let mut spots = Vec::with_capacity(edges.len());
    let mut edges = edges.iter().peekable();
    let mut units = 0;
    for (index, piece) in pieces.iter().enumerate() {
        for (byte, c) in piece.text.char_indices() {
            while edges
                .next_if(|edge| **edge < units + c.len_utf16())
                .is_some()
            {
                spots.push((index, byte));
            }
            units += c.len_utf16();
        }
        // The end of the piece, before its separator.
        while edges.next_if(|edge| **edge <= units).is_some() {
            spots.push((index, piece.text.len()));
        }
        units += 1;
    }
    spots
}

fn paint(piece: &mut Piece, places: &[(usize, usize, usize, u32)]) {
    let mut edges: Vec<usize> = places.iter().flat_map(|p| [p.1, p.2]).collect();
    edges.sort_unstable();
    edges.dedup();
    let mut edges = edges.into_iter().peekable();
    let mut at = 0;
    let mut parts = Vec::with_capacity(piece.parts.len() + edges.len());
    for part in &piece.parts {
        let end = at + part.len;
        while at < end {
            while edges.next_if(|edge| *edge <= at).is_some() {}
            let to = edges.peek().map_or(end, |edge| end.min(*edge));
            let over = places.iter().rev().find(|p| p.1 <= at && at < p.2);
            let mut part = *part;
            part.len = to - at;
            part.look.mark = over.map(|place| place.3);
            parts.push(part);
            at = to;
        }
    }
    piece.parts = parts;
}
