//! What the session records. One event is one line of `events.jsonl`.
//!
//! Text appears only for the session's own practice hosts and prompts
//! (docs/device-session.md, rule 5); a recorder must not build a text-bearing
//! event for anything else.
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use std::fmt;

mod header;
mod key;
mod nature;
mod place;
mod stamp;

pub use header::{Header, PaneSize};
pub use key::{KeyPhase, Origin, Outcome, base, chord};
pub use place::{Cell, Cells, Rect, Size, Spot};
pub use stamp::{Stamped, parse_record};

/// Who owns text input when an event happens.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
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
    /// Undocked and as wide as the screen, whole or in two halves: UIKit does
    /// not tell them apart, so only the owner does.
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
    /// A pointer moved over the window without a button: no contact.
    Hover,
}

/// The button of a pointer that was pressed for a contact.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Button {
    Primary,
    Secondary,
    /// The pointer touched without a press.
    None,
}

/// What lay under a contact besides yebisu itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Over {
    /// The session's own card. Such a contact is none on the app.
    Card,
}

/// The call that handed a text over.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Via {
    /// `insertText:`.
    Insert,
    /// `unmarkText`, which confirms what is marked.
    Unmark,
    /// yebisu made the text from a key by itself.
    Key,
}

/// What the option "Candidate" lets yebisu offer UIKit for a clause.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Shape {
    /// The whole clause.
    Clause,
    /// One cell where the clause begins.
    Caret,
}

/// Who asked for a place in the marked text.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Asker {
    /// `firstRectForRange:`, which places the candidate window.
    #[default]
    Uikit,
    /// GPUI, for the caret.
    Gpui,
}

/// Who did something that both can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    App,
    Host,
    System,
}

/// What yebisu hands to the system.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Opening {
    Browser,
    Notification,
}

/// What yebisu found on the pasteboard, without its content.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Found {
    /// `text` or `image`, as yebisu took it.
    pub kind: String,
    pub size: u64,
    /// The session itself had put it there.
    #[serde(default)]
    pub own: bool,
}

/// What happened. Field names are part of the file format; a field that came
/// later has a default, so an older record stays readable.
///
/// A cause is recorded before its effect leaves the app: a key or a
/// confirmation before it is sent to the host. The host notes its input on
/// another thread, and input that comes before its cause looks like input
/// that nobody typed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "k", rename_all = "snake_case")]
pub enum Event {
    /// The session put a gesture on the screen (`attempt` counts from 1).
    Gesture { id: String, attempt: u32 },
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
        /// Where the marked text begins in its field, in UTF-16.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<usize>,
        /// The text client UIKit called, counted from the launch.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<u64>,
        /// That client had been replaced before.
        #[serde(default, skip_serializing_if = "is_false")]
        retired: bool,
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
        #[serde(default, skip_serializing_if = "Option::is_none")]
        via: Option<Via>,
        /// As for [`Event::Mark`].
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<u64>,
        #[serde(default, skip_serializing_if = "is_false")]
        retired: bool,
    },
    /// yebisu threw marked text away. After an explicit `paste` or a
    /// `select off` the owner still has to decide what a late confirmation is
    /// (see [`LATE_IS_OPEN`]).
    Discard { field: Field, why: String },
    /// UIKit asked where a range of the marked text is; it places the candidate
    /// window there. `painted` is where the same range of the same text was
    /// last drawn, as it was drawn, taken from the drawing and not computed
    /// again for the answer; `None` while that text was not drawn yet, or not
    /// since the terminal changed its size. UIKit often asks just before the
    /// drawing, so the recorder repeats the event with `painted` once that is
    /// done, with the `offered` that UIKit got. A question from before a change
    /// of size is not repeated after it: that would look as if UIKit had asked
    /// again.
    Candidate {
        range: (usize, usize),
        offered: Rect,
        painted: Option<Rect>,
        /// The area the terminal (or popup) may draw in.
        area: Rect,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<Field>,
        /// The option in force. Records without it cut `painted` to the width
        /// of `offered` for a caret.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        shape: Option<Shape>,
        #[serde(default)]
        asked_by: Asker,
    },
    /// A key the app was told about, spelled as in [`chord`]. While marked
    /// text is open UIKit keeps the press for the input method, so only the
    /// `Up` shows; every `Up` is recorded, whoever took the press.
    Key {
        phase: KeyPhase,
        chord: String,
        origin: Origin,
        outcome: Outcome,
        /// The key's HID usage.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        usage: Option<u16>,
        /// What UIKit says the key types.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        characters: Option<String>,
    },
    /// The modifier keys held now, after one went down or up.
    Modifiers {
        ctrl: bool,
        alt: bool,
        shift: bool,
        cmd: bool,
        /// Only `hardware` is a hand on a keyboard. Missing in a record from before
        /// it was kept, which then shows no hand.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        origin: Option<Origin>,
    },
    /// The card asks for the next round of a cycle, or the hand did it (`over`).
    Round {
        /// Its place in the cycle (`catalog::Cycle::rounds`).
        step: usize,
        /// The key or the name of the text.
        what: String,
        /// Rounds still to do, this one included.
        left: usize,
        #[serde(default, skip_serializing_if = "is_false")]
        over: bool,
    },
    /// A practice host received input.
    Received {
        at: At,
        what: Received,
        /// The bytes as they came, in hex.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        bytes: Option<String>,
        /// The host's own count of its connections, this one included.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        link: Option<u64>,
    },
    /// A practice host received a command (`pane.split`, `tab.create`, ...).
    Request {
        host: String,
        method: String,
        #[serde(default)]
        target: Option<String>,
        /// `direction`, `label`, `query`, `history`, `lines`, `columns`,
        /// `rows`, and for an `attach` the count `link`.
        #[serde(default, skip_serializing_if = "Map::is_empty")]
        args: Map<String, Value>,
    },
    /// A practice host did something on cue (`focus_pane p2`, `popup`,
    /// `arrange`, `fault burst`, ...) or by itself (`answered pane.split`,
    /// `sent snapshot`, `block` for a text that was printed to be selected).
    Host {
        host: String,
        did: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        spot: Option<Spot>,
    },
    /// Who takes text now.
    Focus {
        field: Field,
        takes_text: bool,
        /// The view UIKit gives the keys to, by yebisu's name for it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        responder: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        client: Option<u64>,
    },
    /// One named fact of the screen changed (the `qa.state` fields, and the
    /// groups `layout.*`, `palette.*`, `find.*`, `search.*`, `rename.*`,
    /// `form.*` and `mode.*` of docs/device-session.md).
    Screen { key: String, value: Value },
    Keyboard {
        placement: Placement,
        /// Empty while hidden, and where UIKit gave none.
        frame: Rect,
        hardware: bool,
        /// The input language as iPadOS names it (`ja-JP`).
        #[serde(default, skip_serializing_if = "Option::is_none")]
        language: Option<String>,
    },
    Geometry {
        width: f32,
        height: f32,
        columns: u16,
        rows: u16,
        /// The terminal's area.
        terminal: Rect,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        screen: Option<Size>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<Size>,
    },
    Lifecycle {
        phase: Phase,
        /// The wall clock, in milliseconds since 1970: the record's own clock
        /// stands still while the iPad sleeps.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        utc: Option<u64>,
    },
    Link {
        host: String,
        state: LinkState,
        generation: u64,
    },
    /// The app's process started; a relaunch shows as a second one.
    Launch { pid: u32 },
    /// The window was closed, and the same process opened another one.
    Reopened,
    Selection {
        /// The selected text, `None` when the selection ended.
        text: Option<String>,
        /// The text spans more than its first cell.
        range: bool,
    },
    /// The pasteboard changed. `text` is what yebisu copied out of a practice
    /// pane, also when it is the wrong text, or a text of the session; never
    /// what another app copied.
    Clipboard {
        change: i64,
        text: Option<String>,
        /// The types UIKit names without asking the owner.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        types: Vec<String>,
        /// Whether yebisu wrote it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        own: Option<bool>,
        /// Whether the session itself did, for a gesture. With neither it was iPadOS or
        /// another app; an older record does not say so.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        put: Option<bool>,
    },
    /// A menu opened (`items`) or closed (no items).
    Menu {
        name: String,
        items: Vec<String>,
        /// Counts the menus, so a new one differs from the old one.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        id: Option<u64>,
        /// The entry that closed it, by its label. The edit bar stays open behind a pick:
        /// its items are still there then.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        picked: Option<String>,
        /// Why it closed: `picked`, or iPadOS's own reason.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ended: Option<String>,
    },
    Touch {
        phase: TouchPhase,
        pointer: Pointer,
        x: f32,
        y: f32,
        /// The cell under it, when it is on the terminal.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        cell: Option<Cell>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        button: Option<Button>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<Over>,
    },
    /// The owner answered a question of the gesture.
    Answer { question: String, choice: String },
    /// The owner says that the hand did its part and nothing happened.
    NothingHappened,
    /// A check the app ran by itself. `open` with `ok: false` says that it found
    /// nothing to judge, which is no failure and never a pass.
    Auto {
        name: String,
        ok: bool,
        detail: String,
        #[serde(default, skip_serializing_if = "is_false")]
        open: bool,
    },
    /// The owner's turn in an attempt began: under which conditions, written
    /// down before the first input.
    Header(Box<Header>),
    /// What a practice host said of itself when the app connected, as the app
    /// read it.
    Hello {
        host: String,
        kind: Kind,
        version: String,
        /// The protocol generation.
        generation: u32,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        codecs: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        methods: Vec<String>,
    },
    /// A UI frame took longer than the budget.
    Stall {
        /// Not `ms`, which is the time of the event on the same line.
        #[serde(rename = "took")]
        ms: u64,
    },
    /// Events were lost because the queue was full. No claim may pass over it.
    Lost { count: u64 },
    /// This part was painted like this in the last frame, by the paint pass or
    /// read back from UIKit. Once without `rect` when it is painted no more.
    /// The names of the parts are in docs/device-session.md.
    Drawn {
        part: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        field: Option<Field>,
        /// [`WITHHELD`] when it could name a saved host.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        /// Selected, latched or checked.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        on: Option<bool>,
        /// The part of it inside its clip; without a size when it was
        /// scrolled out of its list. A caret is at least a point wide.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        rect: Option<Rect>,
        /// Nothing of it was cut off.
        #[serde(default = "yes", skip_serializing_if = "is_true")]
        whole: bool,
        /// Another front layer lies over its middle: painted, but not seen.
        #[serde(default, skip_serializing_if = "is_false")]
        covered: bool,
        /// Its cells, for a part of the terminal.
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        cells: Vec<Cells>,
    },
    /// A terminal surface of this host and link generation was painted.
    Frame {
        host: String,
        generation: u64,
        columns: u16,
        rows: u16,
        /// It is the retained frame under the veil.
        #[serde(default)]
        kept: bool,
        /// The marker lines of the session that are wholly readable on it.
        #[serde(default)]
        marks: Vec<String>,
    },
    /// The history moved. By the host: it was told to scroll its view by
    /// `lines`, more than 0 towards older rows. By the app: the first painted
    /// row became `top`, counted from the oldest row, parts of a row included.
    /// Not the distance from the bottom, which grows with every printed line.
    Scrolled {
        at: At,
        by: By,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        lines: Option<f64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        top: Option<f64>,
    },
    /// yebisu handed an address or a notification to the system, which took it
    /// or not. Unknown for an address: nobody tells yebisu.
    Opened {
        to: Opening,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        address: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        accepted: Option<bool>,
    },
    /// yebisu itself read the pasteboard's content; nothing on it is `None`.
    PasteboardRead {
        /// The field or command that asked.
        by: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        got: Option<Found>,
    },
    /// This line is in the diagnostics log.
    Log {
        code: String,
        /// The line's `time`.
        time: String,
        /// The line's `ms`.
        at_ms: u64,
    },
    /// By the system: iPadOS reported a screenshot. By the app: the session
    /// saved the window's own picture.
    Picture {
        by: By,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        file: Option<String>,
        /// The parts that were painted at that moment.
        #[serde(default)]
        parts: Vec<String>,
    },
}

/// What stands for a text that could name a saved host (rule 5 of
/// docs/device-session.md).
pub const WITHHELD: &str = "withheld";

/// Why yebisu threw a composition away when the owner asked for it by an
/// explicit Paste or by Select off. Whether a confirmation that UIKit delivers
/// after that is new input is an open decision (dc-log-p8/p8r2-4.6), so no check
/// settles it.
pub const LATE_IS_OPEN: &[&str] = &["paste", "select off"];

fn yes() -> bool {
    true
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_false(value: &bool) -> bool {
    !*value
}
