//! A mod's formatted text as a flat list of blocks and pieces of text. The
//! source comes from the wire, so it is read here once, on the background
//! task that builds the scene, into bounded types; the UI thread only draws
//! them. Nothing is loaded: an image is its words, a web address a link that
//! opens only when the person asks for it.
mod blocks;
pub(super) mod hidden;
mod html;
mod inline;
mod marks;
mod rich;
mod syntax;

use crate::terminal_links;
use std::sync::Arc;
use yebisu_mod_wire::TextFormat;

/// What one scene may hold. Text over it is kept as it was typed.
const UNITS: usize = 6_000;
const PARTS: usize = 40_000;

/// What the scene's documents may still take.
#[derive(Debug)]
pub(crate) struct Budget {
    /// Blocks and pieces of text; a table takes one for each cell.
    units: usize,
    parts: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            units: UNITS,
            parts: PARTS,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Options {
    /// Off: tags are drawn as they were typed.
    pub(crate) raw_html: bool,
    /// Off: a code block has no frame of its own.
    pub(crate) code_box: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            raw_html: true,
            code_box: true,
        }
    }
}

/// How one part of a piece looks.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Look {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) strike: bool,
    pub(crate) code: bool,
    /// Which of [`Piece::links`] these words name.
    pub(crate) link: Option<usize>,
    /// Which of [`Piece::images`] this text stands for.
    pub(crate) image: Option<usize>,
    /// What a word of code is.
    pub(crate) word: Option<Word>,
    /// The mod's highlight behind it, 0xRRGGBBAA.
    pub(crate) mark: Option<u32>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Part {
    /// In UTF-8 bytes.
    pub(crate) len: usize,
    pub(crate) look: Look,
}

/// An image the text names. The wire carries no bytes for it, so its words
/// are drawn, as for an image that cannot load.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Image {
    pub(crate) source: String,
    pub(crate) alt: String,
}

/// Text that is laid out as one: a paragraph, a table cell, a code block.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Piece {
    pub(crate) text: Arc<str>,
    /// Their lengths add up to the text's.
    pub(crate) parts: Vec<Part>,
    /// Checked web addresses.
    pub(crate) links: Vec<Arc<str>>,
    pub(crate) images: Vec<Image>,
    /// A table cell: a selection that starts in it stays in it.
    pub(crate) cell: bool,
    /// The next piece is in the same table row.
    pub(crate) row_goes_on: bool,
}

impl Piece {
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            text: text.into(),
            parts: vec![Part {
                len: text.len(),
                look: Look::default(),
            }],
            ..Self::default()
        }
    }

    /// What stands between this piece and the next in copied text.
    pub(crate) fn separator(&self) -> char {
        if self.row_goes_on { ' ' } else { '\n' }
    }

    /// The parts with the byte range of each.
    pub(crate) fn ranges(&self) -> impl Iterator<Item = (std::ops::Range<usize>, Look)> {
        let mut end = 0;
        self.parts.iter().map(move |part| {
            let start = end;
            end += part.len;
            (start..end, part.look)
        })
    }

    /// The address of the link at `offset`, and the words it is drawn as.
    pub(crate) fn link_at(&self, offset: usize) -> Option<(&Arc<str>, String)> {
        let (_, look) = self.ranges().find(|(range, _)| range.contains(&offset))?;
        let link = look.link?;
        let parts = self.ranges().filter(|(_, look)| look.link == Some(link));
        let words = parts.filter_map(|(range, _)| self.text.get(range));
        Some((self.links.get(link)?, words.collect()))
    }
}

/// What a block is; the numbers are places in [`Document::pieces`].
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Body {
    Text(usize),
    Heading {
        /// 1 to 6.
        level: u8,
        piece: usize,
    },
    Code {
        piece: usize,
        language: String,
        boxed: bool,
    },
    /// `rows` rows of `columns` cells, the heading row first.
    Table {
        first: usize,
        columns: usize,
        rows: usize,
        align: Vec<Align>,
    },
    Rule,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Align {
    #[default]
    Start,
    Center,
    End,
}

/// Where a block stands: lists and quotes are not nested boxes but a depth.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// Lists around the block.
    pub(crate) indent: u8,
    /// Quotes around the block.
    pub(crate) quote: u8,
    /// The list item's sign, on its first block.
    pub(crate) marker: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Block {
    pub(crate) place: Place,
    pub(crate) body: Body,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Document {
    pub(crate) blocks: Vec<Block>,
    /// Every text of the document, in reading order.
    pub(crate) pieces: Vec<Piece>,
}

impl Document {
    pub(crate) fn read(
        source: &str,
        format: TextFormat,
        options: Options,
        budget: &mut Budget,
    ) -> Self {
        let source = &*hidden::shown(source);
        let mut writer = Writer {
            document: Self::default(),
            options,
            budget,
        };
        match format {
            TextFormat::Markdown => blocks::read(source, &mut writer),
            TextFormat::Html => html::read(source, &mut writer),
        }
        writer.document
    }

    /// `text` as one paragraph, as it is.
    pub(crate) fn plain(text: &str) -> Self {
        Self {
            blocks: vec![Block {
                place: Place::default(),
                body: Body::Text(0),
            }],
            pieces: vec![Piece::plain(&hidden::shown(text))],
        }
    }

    /// Whether one selection may hold pieces `a` and `b`: a table cell is
    /// selected alone.
    pub(crate) fn together(&self, a: usize, b: usize) -> bool {
        let cell = self.pieces.get(a).is_some_and(|piece| piece.cell);
        a == b || !cell
    }

    /// The words alone, a line for each piece, at most `limit` bytes or so.
    pub(crate) fn words(&self, limit: usize) -> String {
        let mut words = String::new();
        for piece in &self.pieces {
            if words.len() >= limit {
                break;
            }
            if !words.is_empty() {
                words.push('\n');
            }
            let end = piece
                .text
                .floor_char_boundary(limit - words.len().min(limit));
            words.push_str(piece.text.get(..end).unwrap_or_default());
        }
        words
    }

    /// How many of the first blocks `units` have room for, and the units left
    /// after them. A block costs one, and one more for each of its pieces.
    pub(crate) fn drawn_within(&self, units: usize) -> (usize, usize) {
        let mut left = units;
        for (at, block) in self.blocks.iter().enumerate() {
            let pieces = match &block.body {
                Body::Table { columns, rows, .. } => columns * rows,
                Body::Rule => 0,
                Body::Text(_) | Body::Heading { .. } | Body::Code { .. } => 1,
            };
            let Some(next) = left.checked_sub(1 + pieces) else {
                return (0, at);
            };
            left = next;
        }
        (left, self.blocks.len())
    }

    pub(crate) fn has_links(&self) -> bool {
        self.pieces.iter().any(|piece| !piece.links.is_empty())
    }

    /// Puts the mod's highlights behind the text. See `marks`.
    pub(crate) fn mark(&mut self, marks: &[Mark]) {
        marks::put(&mut self.pieces, marks);
    }
}

pub(crate) use marks::Mark;
pub(crate) use syntax::Word;

/// `value` when it is a web address. One with a sign in it is not the mod's.
fn web_address(value: &str) -> Option<String> {
    terminal_links::web_address(value).filter(|url| !url.contains(hidden::SIGN))
}

/// The web address `text` starts with, if any.
fn web_token(text: &str) -> Option<&str> {
    terminal_links::web_token(text).filter(|url| !url.contains(hidden::SIGN))
}

/// A document while it is read.
struct Writer<'a> {
    document: Document,
    options: Options,
    budget: &'a mut Budget,
}

impl Writer<'_> {
    /// Whether `count` more blocks and pieces still fit.
    fn fits(&self, count: usize) -> bool {
        count <= self.budget.units
    }

    fn piece(&mut self, piece: Piece) -> usize {
        self.budget.units = self.budget.units.saturating_sub(1);
        self.document.pieces.push(piece);
        self.document.pieces.len() - 1
    }

    fn block(&mut self, place: Place, body: Body) {
        self.budget.units = self.budget.units.saturating_sub(1);
        self.document.blocks.push(Block { place, body });
    }

    fn text(&mut self, place: Place, source: &str) {
        let piece = inline::read(source, self.options, self.budget);
        // Nothing but tags and comments.
        if piece.text.is_empty() {
            return;
        }
        let piece = self.piece(piece);
        self.block(place, Body::Text(piece));
    }

    fn code(&mut self, place: Place, language: &str, text: &str) {
        let mut piece = Piece::plain(text);
        if let Some(parts) = syntax::parts(language, text)
            && let Some(left) = self.budget.parts.checked_sub(parts.len())
        {
            self.budget.parts = left;
            piece.parts = parts;
        }
        let piece = self.piece(piece);
        let body = Body::Code {
            piece,
            language: language.to_owned(),
            boxed: self.options.code_box,
        };
        self.block(place, body);
    }

    /// The rest of a source that is over the budget, as it was typed.
    fn rest(&mut self, source: &str) {
        let source = source.trim_matches('\n');
        if !source.is_empty() {
            let piece = self.piece(Piece::plain(source));
            self.block(Place::default(), Body::Text(piece));
        }
    }
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
