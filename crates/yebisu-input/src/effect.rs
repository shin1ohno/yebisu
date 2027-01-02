//! What the core asks the app to do.
use crate::{
    key::Stroke,
    world::{FieldId, Where},
};

/// One thing for a terminal, in order.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Item {
    Text(String),
    Key(Stroke, Phase),
    /// The paste the app prepared under this number.
    Paste(u64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Phase {
    Press,
    Repeat,
    Release,
}

/// What a key did in a field, for the surface that owns it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum FieldEvent {
    Changed,
    /// Return; `true` with Shift.
    Submit(bool),
    /// Escape.
    Cancel,
    Up,
    Down,
    /// Command-V: the app reads the clipboard and calls `Core::paste_text`.
    Paste,
}

/// Why something typed did not reach a place. Static names only: neither a
/// key nor text is ever part of a reason.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Why {
    /// No place showed a cursor.
    NoCursor,
    /// The terminal it was typed for is gone.
    TerminalGone,
    /// The switch it was typed for did not happen.
    SwitchFailed,
    /// The field it was typed for is closed.
    FieldClosed,
    /// The field does not take this text, or is full.
    FieldRefused,
    /// Too much is waiting for the terminal.
    QueueFull,
}

impl Why {
    pub const ALL: [Self; 6] = [
        Self::NoCursor,
        Self::TerminalGone,
        Self::SwitchFailed,
        Self::FieldClosed,
        Self::FieldRefused,
        Self::QueueFull,
    ];
    /// The diagnostics code.
    pub const fn code(self) -> &'static str {
        match self {
            Self::NoCursor => "input_refused_no_cursor",
            Self::TerminalGone => "input_refused_terminal_gone",
            Self::SwitchFailed => "input_refused_switch_failed",
            Self::FieldClosed => "input_refused_field_closed",
            Self::FieldRefused => "input_refused_field",
            Self::QueueFull => "input_refused_queue_full",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Effect<T, C> {
    /// Hand this to the terminal now, in this order.
    Send(T, Item),
    /// Run an app command its key asked for.
    Run(C, Where),
    Field(FieldId, FieldEvent),
    /// Put this on the clipboard.
    Copy(String),
    /// Typing in the terminal ends a selection there.
    EndSelection,
    Refused(Why),
    /// Put a block on the main queue. In it, outside any borrow: ask
    /// `Core::drains`; if it says so, tell UIKit that the text changed
    /// (`textWillChange:` and `textDidChange:`); call `Core::quiet` and do what
    /// it answers; ask `Core::tells`, and tell UIKit again if it says so.
    AskQuiet,
}

impl<T, C> Effect<T, C> {
    /// Whether the app may show the cursor somewhere else after it, or
    /// change the text at it.
    pub(crate) fn may_move(&self) -> bool {
        matches!(
            self,
            Self::Run(..)
                | Self::Field(
                    _,
                    FieldEvent::Submit(_) | FieldEvent::Cancel | FieldEvent::Paste
                )
        )
    }
}

/// Whether the app took a press, or UIKit is to type it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Answer {
    Taken,
    Pass,
}

/// What the app's shortcuts make of a press.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Route<C> {
    /// Not a shortcut: the place gets it.
    Type,
    Run(C),
    /// Part of a chord, or a chord's second key without a command.
    Swallow,
}

/// The app's shortcuts, including chords with a prefix key.
pub trait Keymap {
    type Command: Clone;
    fn route(&mut self, at: Where, stroke: &Stroke) -> Route<Self::Command>;
    /// A chord waits for its next key.
    fn armed(&self) -> bool {
        false
    }
    /// Whether the shortcut of this press runs again with each repeat, as a
    /// zoom key does. Every other one runs once per press.
    fn repeats(&self, _: &Stroke) -> bool {
        false
    }
    /// The place changed, or text came that no key types: a chord ends.
    fn disarm(&mut self) {}
}

/// No shortcuts.
#[derive(Clone, Copy, Debug, Default)]
pub struct NoKeys;

impl Keymap for NoKeys {
    type Command = ();
    fn route(&mut self, _: Where, _: &Stroke) -> Route<()> {
        Route::Type
    }
}
