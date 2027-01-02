//! text_gate.rs:14-106 of 2c5fd08: why the terminal takes text or does not.
//! `shortcuts` is left out; input.rs:123 always passes false.

#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Facts {
    pub settings_modal: bool,
    /// A terminal is open and no sheet covers it.
    pub terminal_owns: bool,
    /// Find is open or its handoff is paused.
    pub find: bool,
    pub focused: bool,
    pub destination: bool,
    /// No destination yet, but one is expected back on a live connection.
    pub hold: bool,
    pub navigating: bool,
    pub palette: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Gate {
    Accepts,
    /// Native text input stays while a frame is pending; the input
    /// callbacks refuse what is typed meanwhile and nothing is replayed.
    Holds,
    Off(&'static str),
}

impl Gate {
    pub fn decide(facts: Facts) -> Self {
        let off = if facts.settings_modal {
            Some("text_off_settings")
        } else if facts.terminal_owns {
            if facts.find {
                Some("text_off_find")
            } else if !facts.focused {
                Some("text_off_focus")
            } else if !facts.destination && !facts.hold {
                Some("text_off_destination")
            } else if facts.navigating {
                Some("text_off_navigating")
            } else if facts.palette {
                Some("text_off_palette")
            } else {
                None
            }
        } else if !facts.focused {
            Some("text_off_sheet")
        } else {
            None
        };
        match off {
            Some(reason) => Self::Off(reason),
            None if facts.terminal_owns && !facts.destination => Self::Holds,
            None => Self::Accepts,
        }
    }

    /// Whether herdr-uikit keeps the text input view first responder.
    pub fn takes_text(self) -> bool {
        matches!(self, Self::Accepts | Self::Holds)
    }
}
