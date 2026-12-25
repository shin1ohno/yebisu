//! Herdr's frame and input types as the engine reads them.

use crate::{Cell, Cursor, Key, Mods, Named, Screen, Style};
use sheprd_backend::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent, FrameData};

/// Modifier bits of `ClientPaneInputEvent::Key` (crossterm's encoding).
const SHIFT: u8 = 1;
const CONTROL: u8 = 2;
const ALT: u8 = 4;

/// One pane's rectangle of a composed frame, read in the pane's own
/// coordinates; cells outside it do not exist for the engine.
#[derive(Clone, Copy, Debug)]
pub struct Pane<'a> {
    pub frame: &'a FrameData,
    pub x: u16,
    pub y: u16,
    pub cols: u16,
    pub rows: u16,
}

impl<'a> Pane<'a> {
    pub fn whole(frame: &'a FrameData) -> Self {
        Self {
            frame,
            x: 0,
            y: 0,
            cols: frame.width,
            rows: frame.height,
        }
    }
}

impl Screen for Pane<'_> {
    fn size(&self) -> (u16, u16) {
        (
            self.cols.min(self.frame.width.saturating_sub(self.x)),
            self.rows.min(self.frame.height.saturating_sub(self.y)),
        )
    }

    fn cell(&self, x: u16, y: u16) -> Option<Cell<'_>> {
        let (cols, rows) = self.size();
        if x >= cols || y >= rows {
            return None;
        }
        let at = usize::from(self.y + y) * usize::from(self.frame.width) + usize::from(self.x + x);
        self.frame.cells.get(at).map(|cell| Cell {
            symbol: &cell.symbol,
            style: Style {
                fg: cell.fg,
                bg: cell.bg,
                modifier: cell.modifier,
            },
            spacer: cell.skip,
        })
    }

    fn cursor(&self) -> Option<Cursor> {
        let cursor = self.frame.cursor.as_ref()?;
        let (cols, rows) = self.size();
        let (x, y) = (cursor.x.checked_sub(self.x)?, cursor.y.checked_sub(self.y)?);
        (x < cols && y < rows).then_some(Cursor {
            x,
            y,
            visible: cursor.visible,
            shape: cursor.shape,
        })
    }
}

/// The engine's key for one input event; `None` for an event that types
/// nothing (a key release, a mouse report).
pub fn key(event: &ClientPaneInputEvent) -> Option<Key> {
    match event {
        ClientPaneInputEvent::TextCommit(text) => Some(Key::Text(text.clone())),
        ClientPaneInputEvent::Paste(text) => Some(Key::Paste(text.clone())),
        ClientPaneInputEvent::Mouse { .. } => None,
        ClientPaneInputEvent::Key {
            kind: ClientKeyKind::Release,
            ..
        } => None,
        ClientPaneInputEvent::Key {
            code,
            modifiers,
            generated_text,
            ..
        } => Some(named(code, *modifiers, generated_text.as_deref())),
    }
}

fn named(code: &ClientKeyCode, modifiers: u8, text: Option<&str>) -> Key {
    let mods = Mods {
        shift: modifiers & SHIFT != 0,
        ctrl: modifiers & CONTROL != 0,
        alt: modifiers & ALT != 0,
        other: modifiers & !(SHIFT | CONTROL | ALT) != 0,
    };
    let name = match code {
        ClientKeyCode::Char(typed) => {
            if mods.ctrl || mods.alt || mods.other {
                return Key::Chord(*typed, mods);
            }
            return Key::Text(text.map_or_else(|| typed.to_string(), str::to_owned));
        }
        ClientKeyCode::BackTab => Named::BackTab,
        ClientKeyCode::Backspace => Named::Backspace,
        ClientKeyCode::Delete => Named::Delete,
        ClientKeyCode::Down => Named::Down,
        ClientKeyCode::End => Named::End,
        ClientKeyCode::Enter => Named::Enter,
        ClientKeyCode::Esc => Named::Esc,
        ClientKeyCode::Home => Named::Home,
        ClientKeyCode::Insert => Named::Insert,
        ClientKeyCode::Left => Named::Left,
        ClientKeyCode::PageDown => Named::PageDown,
        ClientKeyCode::PageUp => Named::PageUp,
        ClientKeyCode::Right => Named::Right,
        ClientKeyCode::Tab => Named::Tab,
        ClientKeyCode::Up => Named::Up,
        ClientKeyCode::F(_) | ClientKeyCode::Null => return Key::Other,
    };
    Key::Named(name, mods)
}
