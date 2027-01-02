//! What the person selected in a mod's text. The text stays on this device:
//! it goes to the clipboard, never to the mod.
use super::markdown::Document;
use std::ops::Range;

/// A place in a document: a piece and a byte in its text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Spot {
    pub(crate) piece: usize,
    pub(crate) offset: usize,
}

/// What a finger or pointer did to a selectable text.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum TextHit {
    Press(Spot),
    /// A double click or a long press: the word at the place.
    Word(Spot),
    Drag(Spot),
    Release,
    /// The press was taken away: its end was not the person's.
    Cancel,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) node: usize,
    /// Where it began: a place, or a whole word.
    anchor: (Spot, Spot),
    head: Spot,
    pub(crate) dragging: bool,
}

impl Selection {
    /// What `hit` on text `node` makes of the selection `now`.
    pub(super) fn after(
        now: Option<Self>,
        node: usize,
        document: &Document,
        hit: TextHit,
    ) -> Option<Self> {
        let begin = |anchor: (Spot, Spot)| Self {
            node,
            anchor,
            head: anchor.1,
            dragging: true,
        };
        match hit {
            TextHit::Press(spot) => Some(begin((spot, spot))),
            TextHit::Word(spot) => Some(begin(word(document, spot))),
            TextHit::Drag(spot) => {
                let mut selection = now?;
                if selection.node == node
                    && selection.dragging
                    && document.together(selection.anchor.0.piece, spot.piece)
                {
                    selection.head = spot;
                }
                Some(selection)
            }
            TextHit::Cancel => now.filter(|selection| !selection.dragging),
            TextHit::Release => {
                let mut selection = now?;
                selection.dragging = false;
                // A press alone selects nothing.
                (!selection.is_empty()).then_some(selection)
            }
        }
    }

    fn ends(&self) -> (Spot, Spot) {
        (self.anchor.0.min(self.head), self.anchor.1.max(self.head))
    }

    pub(crate) fn is_empty(&self) -> bool {
        let (start, end) = self.ends();
        start == end
    }

    /// The piece it began in, which holds it when that is a table cell.
    pub(crate) fn origin(&self) -> usize {
        self.anchor.0.piece
    }

    /// What is selected of piece `piece`, `len` bytes long.
    pub(crate) fn within(&self, piece: usize, len: usize) -> Option<Range<usize>> {
        let (start, end) = self.ends();
        if !(start.piece..=end.piece).contains(&piece) {
            return None;
        }
        let from = if piece == start.piece {
            start.offset
        } else {
            0
        };
        let to = if piece == end.piece { end.offset } else { len };
        let range = from.min(len)..to.min(len);
        (!range.is_empty()).then_some(range)
    }

    /// The selected text, as the person reads it.
    pub(super) fn text(&self, document: &Document) -> String {
        let (start, end) = self.ends();
        let mut text = String::new();
        for index in start.piece..=end.piece {
            let Some(piece) = document.pieces.get(index) else {
                break;
            };
            if let Some(range) = self.within(index, piece.text.len()) {
                text.push_str(piece.text.get(range).unwrap_or_default());
            }
            if index < end.piece {
                text.push(piece.separator());
            }
        }
        text
    }
}

/// The word around `spot`, or the one character there.
fn word(document: &Document, spot: Spot) -> (Spot, Spot) {
    let text = document.pieces.get(spot.piece).map(|piece| &*piece.text);
    let (before, after) = text
        .and_then(|text| text.split_at_checked(spot.offset))
        .unwrap_or_default();
    let in_word = |c: &char| c.is_alphanumeric() || *c == '_';
    let len = |c: char| c.len_utf8();
    let back: usize = before.chars().rev().take_while(in_word).map(len).sum();
    let mut on: usize = after.chars().take_while(in_word).map(len).sum();
    if back + on == 0 {
        on = after.chars().next().map_or(0, len);
    }
    let at = |offset| Spot { offset, ..spot };
    (at(spot.offset - back), at(spot.offset + on))
}
