//! Runs of the lab as text: step names, and a run's state for a person.
use crate::{
    app::{Name, Surface},
    machine::Machine,
    sim::Sim,
    step::{Key, Reset, Step},
};

fn surface(name: &str) -> Option<Surface> {
    Surface::ALL
        .into_iter()
        .find(|surface| surface.name() == name)
}

fn terminal(name: &str) -> Option<Name> {
    match name {
        "a" => Some(Name::A),
        "b" => Some(Name::B),
        "popup" => Some(Name::Popup),
        "other" => Some(Name::Other),
        _ => None,
    }
}

fn key(name: &str) -> Option<Key> {
    Some(match name {
        "letter" => Key::Letter,
        "accent" => Key::Accent,
        "return" => Key::Return,
        "escape" => Key::Escape,
        "delete" => Key::Delete,
        "arrow" => Key::Arrow,
        "interrupt" => Key::Interrupt,
        "control" => Key::Control,
        "paste" => Key::Paste,
        name => Key::Open(surface(name)?),
    })
}

/// The step a word names: `press:letter`, `open:find`, `drop`.
pub fn step(word: &str) -> Option<Step> {
    let (kind, of) = word.split_once(':').unwrap_or((word, ""));
    Some(match kind {
        "press" => Step::Press(key(of)?),
        "lift" => Step::Lift(key(of)?),
        "repeat" => Step::Repeat,
        "soft-letter" => Step::SoftLetter,
        "soft-return" => Step::SoftReturn,
        "soft-delete" => Step::SoftDelete,
        "band-control" => Step::BandControl,
        "band-escape" => Step::BandEscape,
        "dictate" => Step::Dictate,
        "hide-keyboard" => Step::HideKeyboard,
        "switch-source" => Step::SwitchSource,
        "accept" => Step::Accept,
        "accept-twice" => Step::AcceptTwice,
        "abandon" => Step::Abandon,
        "turn" => Step::Turn,
        "told" => Step::Told(match of {
            "forgets" => Reset::Forgets,
            "commits" => Reset::Commits,
            "keeps" => Reset::Keeps,
            _ => return None,
        }),
        "acquire" => Step::Acquire,
        "resign" => Step::Resign,
        "open" => Step::TapOpen(surface(of)?),
        "close" => Step::TapClose,
        "tap-field" => Step::TapField(of.parse().ok()?),
        "tap-terminal" => Step::TapTerminal,
        "menu" => Step::Menu,
        "menu-gone" => Step::MenuGone,
        "paste-ready" => Step::PasteReady,
        "paste-failed" => Step::PasteFailed,
        "switch-tab" => Step::SwitchTab(terminal(of)?),
        "answer" => Step::Answer,
        "answer-failed" => Step::AnswerFailed,
        "remote-focus" => Step::RemoteFocus(terminal(of)?),
        "popup" => Step::Popup,
        "popup-gone" => Step::PopupGone,
        "resize" => Step::Resize,
        "frame" => Step::Frame,
        "report-all" => Step::ReportAll,
        "drop" => Step::Drop,
        "redial" => Step::Redial,
        "background" => Step::Background,
        "return" => Step::Return,
        "switch-host" => Step::SwitchHost,
        _ => return None,
    })
}

/// The word for a step; `step` reads it back.
pub fn word(step: Step) -> String {
    let key = |key: Key| match key {
        Key::Letter => "letter",
        Key::Accent => "accent",
        Key::Return => "return",
        Key::Escape => "escape",
        Key::Delete => "delete",
        Key::Arrow => "arrow",
        Key::Interrupt => "interrupt",
        Key::Control => "control",
        Key::Paste => "paste",
        Key::Open(surface) => surface.name(),
    };
    let terminal = |name: Name| match name {
        Name::A => "a",
        Name::B => "b",
        Name::Popup => "popup",
        Name::Other => "other",
    };
    match step {
        Step::Press(of) => format!("press:{}", key(of)),
        Step::Lift(of) => format!("lift:{}", key(of)),
        Step::Told(reset) => format!(
            "told:{}",
            match reset {
                Reset::Forgets => "forgets",
                Reset::Commits => "commits",
                Reset::Keeps => "keeps",
            }
        ),
        Step::TapOpen(surface) => format!("open:{}", surface.name()),
        Step::TapField(field) => format!("tap-field:{field}"),
        Step::SwitchTab(name) => format!("switch-tab:{}", terminal(name)),
        Step::RemoteFocus(name) => format!("remote-focus:{}", terminal(name)),
        Step::Repeat => "repeat".into(),
        Step::SoftLetter => "soft-letter".into(),
        Step::SoftReturn => "soft-return".into(),
        Step::SoftDelete => "soft-delete".into(),
        Step::BandControl => "band-control".into(),
        Step::BandEscape => "band-escape".into(),
        Step::Dictate => "dictate".into(),
        Step::HideKeyboard => "hide-keyboard".into(),
        Step::SwitchSource => "switch-source".into(),
        Step::Accept => "accept".into(),
        Step::AcceptTwice => "accept-twice".into(),
        Step::Abandon => "abandon".into(),
        Step::Turn => "turn".into(),
        Step::Acquire => "acquire".into(),
        Step::Resign => "resign".into(),
        Step::TapClose => "close".into(),
        Step::TapTerminal => "tap-terminal".into(),
        Step::Menu => "menu".into(),
        Step::MenuGone => "menu-gone".into(),
        Step::PasteReady => "paste-ready".into(),
        Step::PasteFailed => "paste-failed".into(),
        Step::Answer => "answer".into(),
        Step::AnswerFailed => "answer-failed".into(),
        Step::Popup => "popup".into(),
        Step::PopupGone => "popup-gone".into(),
        Step::Resize => "resize".into(),
        Step::Frame => "frame".into(),
        Step::ReportAll => "report-all".into(),
        Step::Drop => "drop".into(),
        Step::Redial => "redial".into(),
        Step::Background => "background".into(),
        Step::Return => "return".into(),
        Step::SwitchHost => "switch-host".into(),
    }
}

/// What a run has come to, one line per fact.
pub fn state<M: Machine>(sim: &Sim<M>) -> Vec<String> {
    let mut lines = vec![format!(
        "open {:?} cursor {:?} responder {} marked {:?} queue {:?}",
        sim.app
            .open
            .iter()
            .map(|open| open.surface.name())
            .collect::<Vec<_>>(),
        sim.app.cursor(),
        sim.uikit.responder,
        sim.uikit.marked,
        sim.uikit.queue,
    )];
    lines.push(
        sim.input
            .describe(&sim.app)
            .into_iter()
            .map(|(name, value)| format!("{name}: {value}"))
            .collect::<Vec<_>>()
            .join(" | "),
    );
    lines
}
