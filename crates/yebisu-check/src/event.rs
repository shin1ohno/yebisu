//! What the session records. One event is one line of `events.jsonl`.
//!
//! Text appears only for the session's own practice hosts and prompts
//! (docs/device-session.md, rule 5); a recorder must not build a text-bearing
//! event for anything else.
use serde::{Deserialize, Serialize};
use std::fmt;

/// A rectangle in window points.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl Rect {
    pub fn right(&self) -> f32 {
        self.x + self.w
    }
    pub fn bottom(&self) -> f32 {
        self.y + self.h
    }
    /// Whether `other` lies inside, with `slack` points allowed on each side.
    pub fn holds(&self, other: &Self, slack: f32) -> bool {
        other.x >= self.x - slack
            && other.y >= self.y - slack
            && other.right() <= self.right() + slack
            && other.bottom() <= self.bottom() + slack
    }
    /// Whether the corners agree within `slack` points.
    pub fn near(&self, other: &Self, slack: f32) -> bool {
        (self.x - other.x).abs() <= slack
            && (self.y - other.y).abs() <= slack
            && (self.right() - other.right()).abs() <= slack
            && (self.bottom() - other.bottom()).abs() <= slack
    }
}

/// Who owns text input when an event happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    Terminal,
    Palette,
    Find,
    Search,
    Rename,
    HostForm,
    Settings,
    SettingsFile,
    /// Nothing takes text.
    Nowhere,
}

/// A key's name in one spelling: GPUI's names (`escape`, `enter`, `backspace`,
/// `up`, `space`, `a`, `?`) after its modifiers in the order
/// `ctrl- alt- shift- cmd- fn-`. The recorder and the practice hosts name keys
/// apart from each other, so every comparison goes through here.
pub fn chord(name: &str) -> String {
    const ORDER: [&str; 5] = ["ctrl", "alt", "shift", "cmd", "fn"];
    let mut held = [false; ORDER.len()];
    let mut rest = name;
    // A lone `-` is a key, and so is the last one in `ctrl--`.
    while let Some((modifier, key)) = rest.split_once('-')
        && !key.is_empty()
    {
        let modifier = match modifier.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => 0,
            "alt" | "option" | "opt" => 1,
            "shift" => 2,
            "cmd" | "command" | "platform" | "super" => 3,
            "fn" | "function" => 4,
            _ => break,
        };
        if let Some(held) = held.get_mut(modifier) {
            *held = true;
        }
        rest = key;
    }
    let key = match rest.to_ascii_lowercase().as_str() {
        "esc" => "escape".to_owned(),
        "return" => "enter".to_owned(),
        "back" => "backspace".to_owned(),
        " " => "space".to_owned(),
        // `A` is the key `a` with Shift, but `Ctrl-C` is written so without it.
        lower if rest.len() == 1 && lower != rest => {
            held[2] |= !held[0] && !held[3];
            lower.to_owned()
        }
        lower if rest.is_ascii() => lower.to_owned(),
        _ => rest.to_owned(),
    };
    let mut spelled = String::new();
    for (name, held) in ORDER.iter().zip(held) {
        if held {
            spelled.push_str(name);
            spelled.push('-');
        }
    }
    spelled + &key
}

/// The key of a chord without its modifiers. A key-up is matched by this
/// part, because its modifiers may have been let go first.
pub fn base(chord: &str) -> &str {
    let mut rest = chord;
    while let Some((modifier, key)) = rest.split_once('-')
        && !key.is_empty()
        && matches!(modifier, "ctrl" | "alt" | "shift" | "cmd" | "fn")
    {
        rest = key;
    }
    rest
}

/// Where a key came from. Only `Hardware` proves a hardware keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Origin {
    /// UIKit delivered a `UIPress` with a key.
    Hardware,
    /// Text without a press: the software keyboard, dictation, a paste.
    Software,
    /// yebisu's own keys above the software keyboard.
    KeyBar,
    /// A native menu command.
    Menu,
    /// A test drove it.
    Synthetic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyPhase {
    Down,
    Repeat,
    Up,
}

/// What yebisu did with a key.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Outcome {
    /// Queued for the terminal.
    Terminal,
    /// Ran the named yebisu command.
    Command(String),
    /// Left to the input method.
    InputMethod,
    /// Went into yebisu's own field.
    Field,
    /// Consumed without effect.
    Swallowed,
    /// Refused, with the static reason.
    Dropped(String),
}

/// A host kind of the practice session.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Herdr1,
    Herdr2,
}

/// The receiving end: a practice host and the pane that got the input.
#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct At {
    pub host: String,
    pub pane: String,
}

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", self.host, self.pane)
    }
}

/// What a practice host received.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Received {
    /// Committed text.
    Text(String),
    /// A key, spelled as in [`chord`], with its phase. A key event that
    /// stands for several repeats is written as that many.
    Key { chord: String, phase: KeyPhase },
    /// A paste of text.
    Paste(String),
    /// A pasted image, by its encoded size and pixels.
    Image { bytes: u64, width: u32, height: u32 },
    /// Bytes that are none of the above, in hex.
    Raw(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placement {
    Hidden,
    Docked,
    Floating,
    Split,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase {
    Active,
    Inactive,
    Background,
    Foreground,
    Disconnected,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LinkState {
    Connecting,
    Connected,
    Disconnected,
    VersionMismatch,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pointer {
    Finger,
    Pencil,
    Trackpad,
    Synthetic,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TouchPhase {
    Began,
    Moved,
    Ended,
    Cancelled,
}

/// What happened. Field names are part of the file format.
///
/// A cause is recorded before its effect leaves the app: a key or a
/// confirmation before it is sent to the host. The host notes its input on
/// another thread, and input that comes before its cause looks like input
/// that nobody typed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Event {
    /// The session put a gesture on the screen (`attempt` counts from 1).
    Gesture {
        id: String,
        attempt: u32,
    },
    /// The marked text is now this, however it changed: the input method set
    /// it, an edit inside it left the rest marked (then `text` is the rest and
    /// `selected` the caret in it), or yebisu changed it by itself, which is
    /// what a rotation must not do. Empty text ends the composition without
    /// confirming it. `selected` is the clause, in UTF-16.
    Mark {
        field: Field,
        text: String,
        selected: Option<(usize, usize)>,
        accepted: bool,
    },
    /// Text left the input method for good. Empty text while composing is a
    /// cancelled composition, however UIKit reports it.
    Commit {
        field: Field,
        text: String,
        /// Whether marked text was open when it came.
        composing: bool,
        /// Whether the field took it: for the terminal, whether it was queued
        /// as text for the pane.
        accepted: bool,
    },
    /// yebisu threw marked text away.
    Discard {
        field: Field,
        why: String,
    },
    /// UIKit asked where a range of the marked text is; it places the candidate
    /// window there. `painted` is where the same range of the same text was
    /// last drawn, taken from the drawing and not computed again for the
    /// answer; `None` while that text was not drawn yet, or not since the
    /// terminal changed its size. UIKit often asks just before the drawing, so
    /// the recorder repeats the event with `painted` once that is done, with
    /// the `offered` that UIKit got. A question from before a change of size is
    /// not repeated after it: that would look as if UIKit had asked again.
    Candidate {
        range: (usize, usize),
        offered: Rect,
        painted: Option<Rect>,
        /// The area the terminal (or popup) may draw in.
        area: Rect,
    },
    /// A key the app was told about, spelled as in [`chord`]. While marked
    /// text is open UIKit keeps the press for the input method, so only the
    /// `Up` shows; every `Up` is recorded, whoever took the press.
    Key {
        phase: KeyPhase,
        chord: String,
        origin: Origin,
        outcome: Outcome,
    },
    /// The modifier keys held now, after one went down or up.
    Modifiers {
        ctrl: bool,
        alt: bool,
        shift: bool,
        cmd: bool,
    },
    /// A practice host received input.
    Received {
        at: At,
        what: Received,
    },
    /// A practice host received a command (`pane.split`, `tab.create`, ...).
    Request {
        host: String,
        method: String,
        #[serde(default)]
        target: Option<String>,
    },
    /// A practice host did something on cue (`focus_pane p2`, `popup`, ...).
    Host {
        host: String,
        did: String,
    },
    /// Who takes text now.
    Focus {
        field: Field,
        takes_text: bool,
    },
    /// One named fact of the screen changed (the `qa.state` fields).
    Screen {
        key: String,
        value: serde_json::Value,
    },
    Keyboard {
        placement: Placement,
        frame: Rect,
        hardware: bool,
    },
    Geometry {
        width: f32,
        height: f32,
        columns: u16,
        rows: u16,
        /// The terminal's area.
        terminal: Rect,
    },
    Lifecycle {
        phase: Phase,
    },
    Link {
        host: String,
        state: LinkState,
        generation: u64,
    },
    /// The app's process started; a relaunch shows as a second one.
    Launch {
        pid: u32,
    },
    Selection {
        /// The selected text, `None` when the selection ended.
        text: Option<String>,
        /// The text spans more than its first cell.
        range: bool,
    },
    /// The pasteboard changed; `text` only when it equals a text the session
    /// put on the screen.
    Clipboard {
        change: i64,
        text: Option<String>,
    },
    /// A menu opened (`items`) or closed (no items).
    Menu {
        name: String,
        items: Vec<String>,
    },
    Touch {
        phase: TouchPhase,
        pointer: Pointer,
        x: f32,
        y: f32,
    },
    /// The owner answered a question of the gesture.
    Answer {
        question: String,
        choice: String,
    },
    /// A check the app ran by itself.
    Auto {
        name: String,
        ok: bool,
        detail: String,
    },
    /// A UI frame took longer than the budget.
    Stall {
        ms: u64,
    },
    /// Events were lost because the queue was full. No claim may pass over it.
    Lost {
        count: u64,
    },
}

/// An event with its place in the record.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Stamped {
    /// Milliseconds since the session began, from a monotonic clock.
    pub ms: u64,
    pub seq: u64,
    #[serde(flatten)]
    pub event: Event,
}

/// Reads a record, one JSON object per line, and refuses one whose order or
/// numbering is broken.
pub fn parse_record(text: &str) -> crate::Result<Vec<Stamped>> {
    let mut events: Vec<Stamped> = Vec::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        let event: Stamped = serde_json::from_str(line)?;
        if let Some(last) = events.last()
            && (event.seq != last.seq + 1 || event.ms < last.ms)
        {
            return Err(crate::Error::Order {
                previous: last.seq,
                found: event.seq,
            });
        }
        events.push(event);
    }
    Ok(events)
}
