//! `NOTES`: what is under the picture. Touch correction, VoiceOver and the
//! software keyboard use it; painting does not.
//!
//! ```text
//! u32 window, u32 frame, u8 flags (1: caret follows, 2: accepts text), [area]
//! u16 regions, each: area, u16 kinds
//! u16 lines, each: area, u16 bytes, UTF-8
//! ```
//!
//! An area is `u16 x, y, width, height` in device pixels.

use crate::{
    Error, Result,
    bytes::{Put, Reader},
    error::at_most,
    geometry::Area,
    limits::{MAX_LINE_BYTES, MAX_LINES, MAX_NOTES_MESSAGE, MAX_REGIONS},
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

    pub(crate) fn put(&self, out: &mut Vec<u8>, window: u32, frame: u32) {
        let count = |count: usize| u16::try_from(count).unwrap_or(u16::MAX);
        out.put_u32(window);
        out.put_u32(frame);
        let caret = if self.caret.is_some() { CARET } else { 0 };
        out.put_u8(caret | if self.accepts_text { ACCEPTS_TEXT } else { 0 });
        if let Some(caret) = self.caret {
            caret.put(out);
        }
        out.put_u16(count(self.regions.len()));
        for region in &self.regions {
            region.area.put(out);
            out.put_u16(region.kinds.0);
        }
        out.put_u16(count(self.lines.len()));
        for line in &self.lines {
            line.area.put(out);
            out.put_u16(count(line.text.len()));
            out.put(line.text.as_bytes());
        }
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

/// Rectangles are not yet known to be inside the window.
pub(crate) fn read_notes(body: &[u8]) -> Result<NotesMessage> {
    let mut reader = Reader::new(body);
    let (window, frame, flags) = (reader.u32()?, reader.u32()?, reader.u8()?);
    if flags & !(CARET | ACCEPTS_TEXT) != 0 {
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
    let count = usize::from(reader.u16()?);
    at_most("regions", count, MAX_REGIONS)?;
    let mut regions = Vec::new();
    for _ in 0..count {
        regions.push(Region {
            area: Area::read(&mut reader)?,
            kinds: Kinds(reader.u16()?),
        });
    }
    let count = usize::from(reader.u16()?);
    at_most("text lines", count, MAX_LINES)?;
    let mut lines = Vec::new();
    for _ in 0..count {
        let area = Area::read(&mut reader)?;
        let bytes = usize::from(reader.u16()?);
        at_most("text line bytes", bytes, MAX_LINE_BYTES)?;
        let text = std::str::from_utf8(reader.take(bytes)?).map_err(|_| Error::Utf8)?;
        lines.push(TextLine {
            area,
            text: text.to_owned(),
        });
    }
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
