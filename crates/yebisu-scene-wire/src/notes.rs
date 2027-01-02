//! `NOTES`: what is under the picture. Touch correction, VoiceOver and the
//! software keyboard use it; painting does not.
//!
//! ```text
//! u32 window, u32 frame, u8 flags (1: caret follows, 2: accepts text,
//!   4: as changes of the notes before), [area]
//! u16 regions, each: area, u16 kinds
//! u16 lines, each: area, u16 bytes, UTF-8
//! ```
//!
//! An area is `u16 x, y, width, height` in device pixels. With flag 4 both lists
//! are told by what the last `NOTES` of the window in this epoch had, whether
//! their frame was acknowledged or not (`notes_delta.rs`).

use std::hash::{DefaultHasher, Hash};

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    error::at_most,
    geometry::Area,
    limits::{MAX_LINE_BYTES, MAX_LINES, MAX_NOTES_MESSAGE, MAX_REGIONS},
    notes_delta::{Entry, put_changes, read_changes},
};

/// All rectangles are in device pixels, like the operations. Later entries
/// are painted above earlier ones.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Notes {
    pub regions: Vec<Region>,
    pub lines: Vec<TextLine>,
    /// Where typed text goes; its width may be 0.
    pub caret: Option<Area>,
    /// Whether a text field has the keyboard.
    pub accepts_text: bool,
}

/// Where an element reacts to a pointer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Region {
    pub area: Area,
    pub kinds: Kinds,
}

/// How an element reacts. Bits this version does not know are kept.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Kinds(pub u16);

impl Kinds {
    pub const CLICK: Self = Self(1);
    /// Handles raw presses or releases.
    pub const PRESS: Self = Self(2);
    /// Handles another button than the left one.
    pub const AUX: Self = Self(4);
    pub const HOVER: Self = Self(8);
    pub const TOOLTIP: Self = Self(16);
    /// Can be dragged, so a finger that moves here does not scroll.
    pub const DRAG: Self = Self(32);
    /// Handles scrolling itself.
    pub const WHEEL: Self = Self(64);
    /// A scroll container.
    pub const SCROLL: Self = Self(128);
    /// Takes the keyboard when pressed.
    pub const FOCUS: Self = Self(256);
    /// A scroll container with content above what it shows. Where a container
    /// has none of these four bits, a scroll step moves nothing.
    pub const MORE_ABOVE: Self = Self(512);
    pub const MORE_BELOW: Self = Self(1024);
    pub const MORE_LEFT: Self = Self(2048);
    pub const MORE_RIGHT: Self = Self(4096);
    /// Handles the right button, so a long press opens a menu, most likely.
    pub const MENU: Self = Self(8192);

    pub fn has_any(self, kinds: Self) -> bool {
        self.0 & kinds.0 != 0
    }
}

impl std::ops::BitOr for Kinds {
    type Output = Self;
    fn bitor(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }
}

/// A painted line of text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextLine {
    pub area: Area,
    pub text: String,
}

const CARET: u8 = 1;
const ACCEPTS_TEXT: u8 = 2;
const CHANGES: u8 = 4;

const HEAD_BYTES: usize = 4 + 4 + 1 + 8 + 2 + 2;
const REGION_BYTES: usize = 10;
const LINE_HEAD_BYTES: usize = 10;

impl Notes {
    /// Cuts what does not fit: areas to the window, texts and lists to their
    /// limits. The entries painted last stay: they are on top.
    pub(crate) fn fitted(&self, window: Area) -> Self {
        let seen = |area: Area| Some(area.clamped(window)).filter(|area| !area.is_empty());
        let mut room = MAX_NOTES_MESSAGE - HEAD_BYTES;
        let mut regions: Vec<Region> = self
            .regions
            .iter()
            .rev()
            .filter_map(|region| {
                let area = seen(region.area)?;
                Some(Region { area, ..*region })
            })
            .take(MAX_REGIONS)
            .collect();
        regions.reverse();
        room -= regions.len() * REGION_BYTES;
        let mut lines: Vec<TextLine> = self
            .lines
            .iter()
            .rev()
            .filter_map(|line| Some((seen(line.area)?, shortened(&line.text))))
            .take(MAX_LINES)
            .map_while(|(area, text)| {
                room = room.checked_sub(LINE_HEAD_BYTES + text.len())?;
                let text = text.to_owned();
                Some(TextLine { area, text })
            })
            .collect();
        lines.reverse();
        Self {
            regions,
            lines,
            caret: self.caret.map(|caret| caret.clamped(window)),
            accepts_text: self.accepts_text,
        }
    }

    /// Refuses rectangles outside a window of this size.
    pub(crate) fn check(&self, window: Area) -> Result<()> {
        let areas = self.regions.iter().map(|region| region.area);
        let lines = self.lines.iter().map(|line| line.area);
        areas
            .chain(lines)
            .chain(self.caret)
            .try_for_each(|area| area.check_inside(window))
    }

    /// The body of the message, by what `before` had if that is shorter.
    pub(crate) fn to_body(&self, window: u32, frame: u32, before: Option<&Self>) -> Vec<u8> {
        let mut whole = self.head(window, frame, 0);
        put_list(&self.regions, &mut whole);
        put_list(&self.lines, &mut whole);
        let Some(before) = before else {
            return whole;
        };
        let mut changes = self.head(window, frame, CHANGES);
        put_changes(&before.regions, &self.regions, &mut changes);
        put_changes(&before.lines, &self.lines, &mut changes);
        if changes.len() < whole.len() {
            changes
        } else {
            whole
        }
    }

    fn head(&self, window: u32, frame: u32, flags: u8) -> Vec<u8> {
        let mut out = Vec::new();
        out.put_u32(window);
        out.put_u32(frame);
        let caret = if self.caret.is_some() { CARET } else { 0 };
        let text = if self.accepts_text { ACCEPTS_TEXT } else { 0 };
        out.put_u8(flags | caret | text);
        if let Some(caret) = self.caret {
            caret.put(&mut out);
        }
        out
    }
}

fn put_list<T: Entry>(entries: &[T], out: &mut Vec<u8>) {
    out.put_u16(u16::try_from(entries.len()).unwrap_or(u16::MAX));
    for entry in entries {
        entry.put(out);
    }
}

fn read_list<T: Entry>(
    reader: &mut Reader<'_>,
    (what, most): (&'static str, usize),
) -> Result<Vec<T>> {
    let count = usize::from(reader.u16()?);
    at_most(what, count, most)?;
    (0..count).map(|_| T::read(reader)).collect()
}

impl Entry for Region {
    fn area(&self) -> Area {
        self.area
    }

    fn area_mut(&mut self) -> &mut Area {
        &mut self.area
    }

    fn looks_like(&self, other: &Self) -> bool {
        let size = |area: Area| (area.w, area.h);
        self.kinds == other.kinds && size(self.area) == size(other.area)
    }

    fn hash_looks(&self, state: &mut DefaultHasher) {
        self.area.hash_size(state);
        self.kinds.0.hash(state);
    }

    fn put(&self, out: &mut Vec<u8>) {
        self.area.put(out);
        out.put_u16(self.kinds.0);
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self> {
        Ok(Self {
            area: Area::read(reader)?,
            kinds: Kinds(reader.u16()?),
        })
    }

    fn bytes(&self) -> usize {
        REGION_BYTES
    }
}

impl Entry for TextLine {
    fn area(&self) -> Area {
        self.area
    }

    fn area_mut(&mut self) -> &mut Area {
        &mut self.area
    }

    fn looks_like(&self, other: &Self) -> bool {
        let size = |area: Area| (area.w, area.h);
        size(self.area) == size(other.area) && self.text == other.text
    }

    fn hash_looks(&self, state: &mut DefaultHasher) {
        self.area.hash_size(state);
        self.text.hash(state);
    }

    fn put(&self, out: &mut Vec<u8>) {
        self.area.put(out);
        out.put_u16(u16::try_from(self.text.len()).unwrap_or(u16::MAX));
        out.put(self.text.as_bytes());
    }

    fn read(reader: &mut Reader<'_>) -> Result<Self> {
        let area = Area::read(reader)?;
        let bytes = usize::from(reader.u16()?);
        at_most("text line bytes", bytes, MAX_LINE_BYTES)?;
        let text = std::str::from_utf8(reader.take(bytes)?).map_err(|_| Error::Utf8)?;
        Ok(Self {
            area,
            text: text.to_owned(),
        })
    }

    fn bytes(&self) -> usize {
        LINE_HEAD_BYTES + self.text.len()
    }
}

/// The start of `text` that fits into one line, cut between characters.
fn shortened(text: &str) -> &str {
    let mut end = text.len().min(MAX_LINE_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

pub(crate) struct NotesMessage {
    pub window: u32,
    pub frame: u32,
    pub notes: Notes,
}

/// Which window a message is for, to find the notes before.
pub(crate) fn window_of(body: &[u8]) -> Result<u32> {
    Reader::new(body).u32()
}

/// `before` are the last notes of this window. Rectangles are not yet known to
/// be inside the window.
pub(crate) fn read_notes(body: &[u8], before: Option<&Notes>) -> Result<NotesMessage> {
    let mut reader = Reader::new(body);
    let (window, frame, flags) = (reader.u32()?, reader.u32()?, reader.u8()?);
    if flags & !(CARET | ACCEPTS_TEXT | CHANGES) != 0 {
        return Err(Error::Unknown {
            what: "notes flags",
            value: flags.into(),
        });
    }
    let caret = if flags & CARET != 0 {
        Some(Area::read(&mut reader)?)
    } else {
        None
    };
    let (regions, lines) = (("regions", MAX_REGIONS), ("text lines", MAX_LINES));
    let (regions, lines) = if flags & CHANGES != 0 {
        let before = before.ok_or(Error::Missing {
            what: "notes before",
            id: window,
        })?;
        let mut room = MAX_NOTES_MESSAGE - HEAD_BYTES;
        (
            read_changes(&mut reader, &before.regions, regions, &mut room)?,
            read_changes(&mut reader, &before.lines, lines, &mut room)?,
        )
    } else {
        (
            read_list(&mut reader, regions)?,
            read_list(&mut reader, lines)?,
        )
    };
    reader.finish()?;
    Ok(NotesMessage {
        window,
        frame,
        notes: Notes {
            regions,
            lines,
            caret,
            accepts_text: flags & ACCEPTS_TEXT != 0,
        },
    })
}
