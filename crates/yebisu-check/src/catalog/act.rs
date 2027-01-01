//! What a gesture has done without the owner.
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// Something the app or a practice host does without the owner.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "do", rename_all = "snake_case", deny_unknown_fields)]
pub enum Act {
    /// Shows the terminal of a practice host (`h1`, `h1b`, `h2`, `h2b`) as
    /// every gesture starts: an empty prompt in pane `p1`, which has the
    /// focus, no key reports, no popup and no fault left from before. A
    /// repeated gesture opens it again. With `prefix` the host's own
    /// configuration names that key instead of Herdr's default (`ctrl-a`). With
    /// `away` nobody answers the dial until `restore`, and yebisu has never been
    /// connected to it: the act is done when the failure is on the screen.
    Open {
        host: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        prefix: Option<String>,
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        away: bool,
    },
    /// Types a line into the practice shell from the host's side, in front or in
    /// `pane`.
    Shell {
        host: String,
        line: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pane: Option<String>,
    },
    /// Prints text on a pane without a shell, in front or on `pane`. Text
    /// without control sequences can be selected: `block` says where it lies.
    Print {
        host: String,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        pane: Option<String>,
        /// Where; without it below what is there already.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        at: Option<Where>,
    },
    /// Moves the prompt right until `left` columns remain before the edge of
    /// the pane, so a short text reaches the edge on every iPad.
    Indent { host: String, left: u16 },
    /// Sets one of yebisu's own options for this gesture.
    Set {
        option: String,
        value: serde_json::Value,
    },
    /// Another controller moves the host's focus to `pane`.
    FocusPane { host: String, pane: String },
    /// Another controller opens or closes a popup.
    Popup { host: String, show: bool },
    /// The host answers commands only after `ms`.
    Delay { host: String, ms: u64 },
    /// The host refuses the next command.
    Refuse { host: String },
    /// The connection breaks.
    Drop { host: String },
    /// New connections succeed again.
    Restore { host: String },
    /// What the host holds back, a dial or an answer, goes on now, and nothing is held
    /// back any more: for a cue on something the hand does. With it a host may hold
    /// back for longer than silence is waited for.
    LetGo { host: String },
    /// The host's daemon restarts with a new boot id.
    Restart { host: String },
    /// The host speaks an incompatible version from now on.
    Incompatible { host: String, on: bool },
    /// The program asks for key reports with releases (kitty flags).
    ReportKeys { host: String, on: bool },
    /// Puts a text on the pasteboard.
    CopyText { text: String },
    /// Puts a generated image on the pasteboard.
    CopyImage {
        width: u32,
        height: u32,
        /// Random pixels, which no encoder makes smaller: a PNG over 16 MiB.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        noise: bool,
        /// A text beside the image.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        text: Option<String>,
    },
    /// Runs a named check on the device.
    Auto { name: String },
    /// The host starts the gesture with this many of each, with fixed ids and
    /// names, a marker word of its own in every tab and pane (`h1/t2`,
    /// `h1/p3`), and `lines` numbered lines above each prompt of the first tab.
    /// The first space has the tabs, and its first tab the panes; every other
    /// one has a single pane. `p1` has the focus, and the agents run in the
    /// first panes. Comes after `open`. Recorded as `arrange`.
    Arrange {
        host: String,
        #[serde(default = "one")]
        spaces: u8,
        #[serde(default = "one")]
        tabs: u8,
        #[serde(default = "one")]
        panes: u8,
        #[serde(default)]
        agents: u8,
        #[serde(default)]
        lines: u32,
        /// Other names for a space (`s1`), a tab (`t2`) or a pane (`p3`).
        #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
        names: BTreeMap<String, String>,
    },
    /// The host answers in an order, or after a delay, that a correct app
    /// survives. Recorded as `fault KIND` when it takes effect.
    Fault { host: String, kind: FaultKind },
    /// The app runs one of its own commands, or opens one of its own sheets, by
    /// itself: recorded as `synthetic`, so it never proves a hand.
    Run {
        command: String,
        #[serde(default)]
        after_ms: u64,
    },
    /// Puts a text into one of yebisu's own fields, as if it had been typed and
    /// confirmed there, with the caret at its end. The field is open and gets the
    /// focus.
    Fill { field: Fillable, text: String },
    /// Selects all of `text`, which the host in front printed last, as a pointer
    /// that was let go does.
    Select { host: String, text: String },
    /// Once yebisu leaves the screen, iPadOS shows a notification after `after_ms`,
    /// by its own clock, so the owner need not count. Opening yebisu with it does
    /// nothing else.
    CallBack { after_ms: u64 },
    /// In this gesture an address that yebisu opens is recorded (`opened`) and not
    /// handed to iPadOS, so the owner stays in yebisu.
    StayHere,
    /// An agent on the board changes its state.
    Agent {
        host: String,
        pane: String,
        state: String,
    },
}

impl Act {
    /// The host that holds something back with this.
    pub(super) fn holder(&self) -> Option<&str> {
        match self {
            Self::Delay { host, .. }
            | Self::Fault {
                host,
                kind: FaultKind::SlowDial(_) | FaultKind::HoldUpload(_),
            } => Some(host),
            _ => None,
        }
    }

    /// How long a host holds its answer back.
    pub(super) fn holds_back(&self) -> u64 {
        match self {
            Self::Delay { ms, .. }
            | Self::Fault {
                kind: FaultKind::SlowDial(ms) | FaultKind::HoldUpload(ms),
                ..
            } => *ms,
            _ => 0,
        }
    }

    /// The host that an act is about.
    pub fn host(&self) -> Option<&str> {
        match self {
            Self::Open { host, .. }
            | Self::Shell { host, .. }
            | Self::Print { host, .. }
            | Self::Indent { host, .. }
            | Self::FocusPane { host, .. }
            | Self::Popup { host, .. }
            | Self::Delay { host, .. }
            | Self::Refuse { host }
            | Self::Drop { host }
            | Self::Restore { host }
            | Self::Restart { host }
            | Self::Incompatible { host, .. }
            | Self::ReportKeys { host, .. }
            | Self::Arrange { host, .. }
            | Self::Fault { host, .. }
            | Self::LetGo { host }
            | Self::Select { host, .. }
            | Self::Agent { host, .. } => Some(host),
            Self::Set { .. }
            | Self::CopyText { .. }
            | Self::CopyImage { .. }
            | Self::Auto { .. }
            | Self::Run { .. }
            | Self::Fill { .. }
            | Self::CallBack { .. }
            | Self::StayHere => None,
        }
    }
}

/// One of yebisu's own fields that the app can fill without a hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Fillable {
    Find,
    Palette,
    /// The fields of the host form (`add_host`, `edit_host`).
    FormHost,
    FormName,
    FormSshOptions,
}

/// Where a text is printed. The screen is cleared first, and the text can be
/// selected.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Where {
    #[serde(default)]
    pub row: Row,
    #[serde(default)]
    pub column: Column,
    /// What is on the screen stays, and so does the text to be selected that was
    /// printed before: for marks beside it, or other words over a row of it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub keep: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Row {
    /// The first one that the edit bar leaves free.
    #[default]
    Free,
    First,
    Middle,
    /// The text ends on the last one above the prompt, so more output moves it.
    Last,
    /// Right above the software keyboard, or below a floating one that lies at the
    /// top: the place that it leaves free nearest to it.
    BesideKeyboard,
    /// This row, counted from 0.
    At(u16),
    /// The one that shows this.
    Over(String),
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Column {
    #[default]
    Left,
    Centre,
    /// The text ends in the last one.
    Right,
}

fn one() -> u8 {
    1
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaultKind {
    /// The connection takes this many milliseconds.
    SlowDial(u64),
    /// The snapshot comes before the reply to the command that caused it.
    SnapshotFirst,
    /// Snapshot, reply and the next snapshot with its surface in one write.
    Burst,
    /// A reply without a snapshot.
    AckOnly,
    /// A Herdr 2 answers the next image after this many milliseconds, or at
    /// `let_go`; the path that yebisu types waits for that.
    HoldUpload(u64),
    /// It never answers the next image. Later ones, and all else, it does.
    LoseUpload,
    /// It answers nothing any more on the connections it has, and keeps them
    /// open. New ones are as ever.
    Silent,
}
