//! What the engine reads: one terminal's cells and cursor, borrowed from the
//! caller for one call. Everything here is untrusted program output.

use std::fmt;

/// A cell's look, in Herdr's own encoding; the engine only copies and
/// compares it (`DIM` and `REVERSED` are the two bits it reads).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Style {
    pub fg: u32,
    pub bg: u32,
    pub modifier: u16,
}

impl Style {
    pub const DIM: u16 = 1 << 1;
    pub const REVERSED: u16 = 1 << 6;

    pub fn dim(self) -> bool {
        self.modifier & Self::DIM != 0
    }

    pub fn reversed(self) -> bool {
        self.modifier & Self::REVERSED != 0
    }
}

/// One cell. A wide character's second column is a `spacer` with no symbol.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Cell<'a> {
    pub symbol: &'a str,
    pub style: Style,
    pub spacer: bool,
}

/// Never prints the symbol.
impl fmt::Debug for Cell<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Cell")
            .field("style", &self.style)
            .field("spacer", &self.spacer)
            .finish_non_exhaustive()
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Cursor {
    pub x: u16,
    pub y: u16,
    pub visible: bool,
    /// DECSCUSR parameter: 0 default, 1/2 block, 3/4 underline, 5/6 bar.
    pub shape: u8,
}

/// One terminal's visible screen. A view with several panes passes the
/// focused pane alone, so no column of a neighbour is ever read.
pub trait Screen {
    /// Columns and rows.
    fn size(&self) -> (u16, u16);
    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>>;
    fn cursor(&self) -> Option<Cursor>;
}

/// What the caller knows about the program beside its screen. Every field is
/// a hint that may be missing or late; the engine never needs one. When one
/// changes without a new screen, `Engine::hint` takes it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Hint<'a> {
    /// The foreground process group leader's name (Herdr 2 reports it) or
    /// the agent Herdr 1 detected: `claude`, `codex`, `vim`, `zsh`, `sudo`.
    pub program: Option<&'a str>,
    /// Bracketed paste (DECSET 2004). Line editors turn it on while they read
    /// a line and off while a command runs, so `Some(false)` at a shell means
    /// that what is typed goes to a command, which may not echo it.
    pub bracketed_paste: Option<bool>,
    pub alternate_screen: Option<bool>,
}
