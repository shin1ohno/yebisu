//! A cell's character, kept inline: the engine copies a screen per frame.

use std::fmt;

/// Bytes kept without a heap allocation; longer clusters are rare emoji.
const INLINE: usize = 14;

#[derive(Clone, PartialEq, Eq)]
pub(crate) enum Sym {
    Inline(u8, [u8; INLINE]),
    Heap(Box<str>),
}

impl Sym {
    pub(crate) fn new(text: &str) -> Self {
        let source = text.as_bytes();
        let mut bytes = [0; INLINE];
        match (bytes.get_mut(..source.len()), u8::try_from(source.len())) {
            (Some(slot), Ok(len)) => {
                slot.copy_from_slice(source);
                Self::Inline(len, bytes)
            }
            _ => Self::Heap(text.into()),
        }
    }

    pub(crate) fn as_str(&self) -> &str {
        match self {
            Self::Inline(len, bytes) => bytes
                .get(..usize::from(*len))
                .and_then(|bytes| std::str::from_utf8(bytes).ok())
                .unwrap_or(""),
            Self::Heap(text) => text,
        }
    }

    /// A blank cell: nothing, or spaces.
    pub(crate) fn blank(&self) -> bool {
        self.as_str().chars().all(|c| c == ' ' || c == '\u{a0}')
    }
}

/// Never prints the character: `Debug` output may reach a log.
impl fmt::Debug for Sym {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(if self.blank() { "_" } else { "#" })
    }
}
