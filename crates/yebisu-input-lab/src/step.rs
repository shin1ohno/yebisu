//! What can happen next. One step is one thing a person, UIKit or the host
//! does; the explorer tries every step that is possible in every state.
use crate::app::{Name, Surface};

/// A hardware key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// A letter, with whatever the input source makes of it.
    Letter,
    /// Another letter, pressed before the first is up: fast typing.
    Second,
    /// A key the layout may hold back for an accent.
    Accent,
    /// `'`: a dead key in some layouts, and a plain one here.
    Quote,
    /// Option-b: Alt-b for a program, or the symbol it types.
    Option,
    /// Option-u, a dead key, where Option is Alt: Alt-u for the program, and
    /// the accent is on the next letter all the same.
    AltDead,
    /// Command-e where Command is Control: Control-e for the program.
    Command,
    /// Control-A as the app's prefix: the next letter is a command.
    Prefix,
    /// Types a space, converts or accepts a composition, ends a syllable.
    Space,
    /// `,` in Pinyin: accepts the composition and types a comma behind it.
    Comma,
    Return,
    Escape,
    Delete,
    Arrow,
    /// Control-C: stops the program, and a composition.
    Interrupt,
    /// A key for the program; in a surface it goes to the next field.
    Tab,
    /// F1: a key for the program that no field has a use for.
    Function,
    /// Control-A: a control key with no meaning to the app.
    Control,
    /// The app's shortcut for a surface.
    Open(Surface),
    /// Command-V.
    Paste,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Source {
    /// Types letters as they are.
    Plain,
    /// Composes with marked text: Japanese, Chinese.
    Composing,
    /// Korean: takes back what it inserted.
    Syllables,
}

/// The language of `Source::Composing`. They differ in what ends a
/// composition (docs/uikit-facts.md F5, F18 to F20).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum Tongue {
    /// Space converts, Escape clears.
    #[default]
    Japanese,
    /// Space accepts, Escape clears. Marked text has gaps between syllables.
    Pinyin,
    /// Space converts, but later than the press. Escape accepts.
    Zhuyin,
}

/// What UIKit does with a composition when it hears that the text changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Reset {
    Forgets,
    Commits,
    Keeps,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Step {
    // The hardware keyboard.
    Press(Key),
    Repeat,
    Lift(Key),
    /// The hardware keyboard goes away. What was down on it never goes up.
    Detach,
    Attach,
    // The software keyboard and the key band.
    SoftLetter,
    SoftReturn,
    SoftDelete,
    BandControl,
    BandEscape,
    Dictate,
    HideKeyboard,
    // The input source.
    SwitchSource,
    SwitchKorean,
    /// The composition is accepted (Return, a candidate, a space).
    Accept,
    /// UIKit commits the first part and goes on composing the rest, as when
    /// a converted word is followed by more letters.
    AcceptPart,
    /// Escape or an emptied composition.
    Abandon,
    // UIKit's own time.
    /// The next thing on the main queue: text of a press, or a marker.
    Turn,
    /// The app's marker runs on an iPad. The app makes UIKit deliver what it
    /// holds before it takes the marker for quiet.
    Quiet,
    /// UIKit marks the same text again, as with new candidates.
    Remark,
    /// Candidates come late, and UIKit marks a word again that is over.
    Refresh,
    /// A frame was drawn and UIKit hears of the text the app changed.
    Told(Reset),
    /// UIKit makes the text view first responder, as asked.
    Acquire,
    /// Another view takes first responder and gives it back to nobody.
    Resign,
    // Surfaces.
    TapOpen(Surface),
    TapClose,
    TapField(u8),
    /// A tap starts a job with what the form holds.
    Job,
    JobDone,
    TapTerminal,
    Menu,
    MenuGone,
    // The clipboard.
    /// A menu or a button pastes where the cursor is.
    TapPaste,
    PasteReady,
    PasteFailed,
    // The host.
    SwitchTab(Name),
    Answer,
    /// The answer comes, and the frame of its terminal does not yet.
    AnswerEarly,
    AnswerFailed,
    /// Another client or the program moves the focus.
    RemoteFocus(Name),
    Popup,
    PopupGone,
    /// The size changes; the frame for it is on the way.
    Resize,
    Frame,
    ReportAll,
    // The connection.
    Drop,
    Redial,
    Background,
    Return,
    /// The app moves to the other host.
    SwitchHost,
}

impl Key {
    /// Whether it types a letter of its own.
    pub fn is_letter(self) -> bool {
        matches!(self, Self::Letter | Self::Second | Self::Quote)
    }

    /// Whether both are the same key of the keyboard, e with one modifier or
    /// another, and cannot be down together.
    pub fn is_on(self, other: Self) -> bool {
        let e = |key| matches!(key, Self::Command | Self::Control);
        self == other || e(self) && e(other)
    }
}

impl Step {
    /// The kind of event, for coverage and for a trace without what was
    /// typed.
    pub fn kind(self) -> &'static str {
        match self {
            Self::Press(Key::Letter) => "key-letter",
            Self::Press(Key::Second) => "key-second-letter",
            Self::Press(Key::Accent) => "key-accent",
            Self::Press(Key::Return) => "key-return",
            Self::Press(Key::Escape) => "key-escape",
            Self::Press(Key::Delete) => "key-delete",
            Self::Press(Key::Arrow) => "key-arrow",
            Self::Press(Key::Quote) => "key-quote",
            Self::Press(Key::Option) => "key-option",
            Self::Press(Key::AltDead) => "key-alt-dead",
            Self::Press(Key::Command) => "key-command",
            Self::Press(Key::Prefix) => "key-prefix",
            Self::Press(Key::Space) => "key-space",
            Self::Press(Key::Comma) => "key-comma",
            Self::Press(Key::Tab) => "key-tab",
            Self::Press(Key::Function) => "key-function",
            Self::Press(Key::Interrupt) => "key-interrupt",
            Self::Press(Key::Control) => "key-control",
            Self::Press(Key::Open(_)) => "key-shortcut",
            Self::Press(Key::Paste) => "key-paste",
            Self::Repeat => "key-repeat",
            Self::Lift(_) => "key-up",
            Self::SoftLetter => "soft-letter",
            Self::SoftReturn => "soft-return",
            Self::SoftDelete => "soft-delete",
            Self::BandControl => "band-control",
            Self::BandEscape => "band-escape",
            Self::Dictate => "dictate",
            Self::HideKeyboard => "hide-keyboard",
            Self::SwitchSource => "switch-source",
            Self::SwitchKorean => "switch-korean",
            Self::Accept => "compose-accept",
            Self::AcceptPart => "compose-accept-part",
            Self::Abandon => "compose-abandon",
            Self::Turn => "late-callback",
            Self::Quiet => "asked-for-quiet",
            Self::Remark => "compose-again",
            Self::Refresh => "word-again",
            Self::Told(_) => "text-changed-told",
            Self::Acquire => "responder-gained",
            Self::Resign => "responder-lost",
            Self::TapOpen(_) => "surface-open",
            Self::TapClose => "surface-close",
            Self::TapField(_) => "field-tap",
            Self::Job => "job-begins",
            Self::JobDone => "job-ends",
            Self::TapTerminal => "terminal-tap",
            Self::Menu => "menu-open",
            Self::MenuGone => "menu-close",
            Self::TapPaste => "paste-tap",
            Self::PasteReady => "paste-ready",
            Self::PasteFailed => "paste-failed",
            Self::SwitchTab(_) => "switch-asked",
            Self::Answer => "switch-answered",
            Self::AnswerEarly => "switch-answered-early",
            Self::AnswerFailed => "switch-failed",
            Self::Detach => "keyboard-detached",
            Self::Attach => "keyboard-attached",
            Self::RemoteFocus(_) => "remote-focus",
            Self::Popup => "popup-open",
            Self::PopupGone => "popup-close",
            Self::Resize => "resize",
            Self::Frame => "late-frame",
            Self::ReportAll => "report-all",
            Self::Drop => "disconnect",
            Self::Redial => "redial",
            Self::Background => "background",
            Self::Return => "foreground",
            Self::SwitchHost => "switch-host",
        }
    }

    /// UIKit's own doing, or a moment of time.
    pub fn is_uikits(self) -> bool {
        matches!(
            self,
            Self::Repeat
                | Self::Turn
                | Self::Quiet
                | Self::Remark
                | Self::Refresh
                | Self::Told(_)
                | Self::Acquire
                | Self::Resign
                | Self::Lift(_)
        )
    }

    /// Whether a person does it.
    pub fn is_by_hand(self) -> bool {
        !matches!(
            self,
            Self::Repeat
                | Self::Turn
                | Self::Quiet
                | Self::Remark
                | Self::Refresh
                | Self::Told(_)
                | Self::Acquire
                | Self::Resign
                | Self::JobDone
                | Self::PasteReady
                | Self::PasteFailed
                | Self::Answer
                | Self::AnswerEarly
                | Self::AnswerFailed
                | Self::Detach
                | Self::Attach
                | Self::RemoteFocus(_)
                | Self::Popup
                | Self::PopupGone
                | Self::Resize
                | Self::Frame
                | Self::ReportAll
                | Self::Drop
                | Self::Redial
        )
    }

    /// Whether a finger touches the terminal: typing must never need it.
    pub fn is_terminal_tap(self) -> bool {
        self == Self::TapTerminal
    }
}
