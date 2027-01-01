//! Herdr [keys] bindings resolved to the existing iPad action catalog.
mod host;
#[cfg(test)]
pub(crate) use host::READ_CONFIG;
mod ime;
mod mods;
mod waiting;
use gpui::{Keystroke, Modifiers};
use sheprd_commands::Command;
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

pub(crate) use host::{HostKeys, Style};
pub(crate) use ime::TerminalInputHandler;

const DEFAULT_PREFIX: &str = "ctrl+b";
const MAX_BYTES: usize = 64 * 1024;
const MAX_BINDINGS_PER_ACTION: usize = 16;

// Herdr 1 config/model.rs and Sheprd's keymap/daemon.rs. A split_vertical
// divides the panes with a vertical border (the new pane is on the right).
const BINDINGS: &[(&str, Command, &str)] = &[
    ("new_tab", Command::Tab, "prefix+c"),
    ("new_worktree", Command::NewWorktree, "prefix+shift+g"),
    ("split_vertical", Command::SplitRight, "prefix+v"),
    ("split_horizontal", Command::SplitDown, "prefix+minus"),
    ("next_tab", Command::NextTab, "prefix+n"),
    ("previous_tab", Command::PreviousTab, "prefix+p"),
    ("move_tab_previous", Command::MoveTabPrevious, ""),
    ("move_tab_next", Command::MoveTabNext, ""),
    ("close_tab", Command::CloseTab, "prefix+shift+x"),
    ("help", Command::Keybinds, "prefix+?"),
    ("focus_pane_left", Command::FocusLeft, "prefix+h"),
    ("focus_pane_right", Command::FocusRight, "prefix+l"),
    ("focus_pane_up", Command::FocusUp, "prefix+k"),
    ("focus_pane_down", Command::FocusDown, "prefix+j"),
    ("cycle_pane_next", Command::NextPane, "prefix+tab"),
    (
        "cycle_pane_previous",
        Command::PreviousPane,
        "prefix+shift+tab",
    ),
    ("close_pane", Command::ClosePane, "prefix+x"),
    ("copy_mode", Command::CopyMode, "prefix+["),
    ("zoom", Command::Zoom, "prefix+z"),
    ("toggle_sidebar", Command::ToggleSidebar, "prefix+b"),
    ("resize_mode", Command::ResizeMode, "prefix+r"),
    // Herdr binds none of these until the user does.
    ("resize_pane_left", Command::ResizeLeft, ""),
    ("resize_pane_right", Command::ResizeRight, ""),
    ("resize_pane_up", Command::ResizeUp, ""),
    ("resize_pane_down", Command::ResizeDown, ""),
    ("next_workspace", Command::NextWorkspace, ""),
    ("previous_workspace", Command::PreviousWorkspace, ""),
    ("next_agent", Command::NextAgent, ""),
    ("previous_agent", Command::PreviousAgent, ""),
];

/// Herdr's bindings that hold a number: `prefix+1..9`, or one digit.
type Numbered = (&'static str, fn(u8) -> Command, &'static [&'static str]);
const NUMBERED: &[Numbered] = &[
    ("switch_tab", Command::TabNumber, &["prefix+1..9"]),
    ("switch_workspace", Command::WorkspaceNumber, &[]),
    ("focus_agent", Command::AgentNumber, &[]),
];

/// How long a move or a resize keeps the prefix for its next key, as tmux's
/// `repeat-time`.
const REPEAT: Duration = Duration::from_millis(500);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fallback {
    Disconnected,
    Loading,
    #[cfg(any(not(target_os = "ios"), target_abi = "sim"))]
    Unavailable,
    MissingFile,
    TooLarge,
    InvalidUtf8,
    InvalidToml,
    MissingPrefix,
    InvalidPrefix,
    Timeout,
    NotRegular,
    ReadFailed,
    PermissionDenied,
}

impl Fallback {
    fn reason(self) -> &'static str {
        match self {
            Self::Disconnected => "No connected host.",
            Self::Loading => "Reading the connected host's Herdr config.",
            #[cfg(any(not(target_os = "ios"), target_abi = "sim"))]
            Self::Unavailable => "The host config is unavailable in this session.",
            Self::MissingFile => "The host's Herdr config file is missing.",
            Self::TooLarge => "The host's Herdr config exceeds 64 KiB.",
            Self::InvalidUtf8 => "The host's Herdr config is not UTF-8.",
            Self::InvalidToml => "The host's Herdr config is not valid TOML.",
            Self::MissingPrefix => "[keys].prefix is missing.",
            Self::InvalidPrefix => "[keys].prefix has no usable key.",
            Self::Timeout => "Reading the host's Herdr config timed out.",
            Self::NotRegular => "The host’s Herdr config is not a regular file.",
            Self::PermissionDenied => "Permission denied reading the host’s Herdr config.",
            Self::ReadFailed => "The host's Herdr config could not be read.",
        }
    }
}

#[derive(Debug)]
struct Binding {
    key: Keystroke,
    command: Command,
    prefixed: bool,
    label: String,
}

#[derive(Debug)]
struct Profile {
    prefixes: Vec<(Keystroke, String)>,
    bindings: Vec<Binding>,
    fallback: Option<Fallback>,
    mods: mods::Overrides,
}

static DEFAULTS: LazyLock<Profile> = LazyLock::new(|| Profile::from_keys(None));

impl Profile {
    fn from_file(file: Result<&[u8], Fallback>) -> Result<Self, Fallback> {
        let bytes = file?;
        if bytes.len() > MAX_BYTES {
            return Err(Fallback::TooLarge);
        }
        let text = std::str::from_utf8(bytes).map_err(|_| Fallback::InvalidUtf8)?;
        let config = text
            .parse::<toml::Table>()
            .map_err(|_| Fallback::InvalidToml)?;
        Ok(Self::from_keys(
            config.get("keys").and_then(toml::Value::as_table),
        ))
    }

    fn from_keys(keys: Option<&toml::Table>) -> Self {
        let value = keys.and_then(|table| table.get("prefix"));
        let mut prefixes: Vec<_> = entries(value)
            .into_iter()
            .flatten()
            .take(MAX_BINDINGS_PER_ACTION)
            .filter_map(|label| {
                let key = parse_key(label)?;
                // Terminal input cannot replay the platform modifier as a key.
                (!key.modifiers.platform).then(|| (key, label.trim().to_owned()))
            })
            .collect();
        let fallback = if prefixes.is_empty() {
            prefixes.extend(parse_key(DEFAULT_PREFIX).map(|key| (key, DEFAULT_PREFIX.to_owned())));
            Some(if value.is_none() {
                Fallback::MissingPrefix
            } else {
                Fallback::InvalidPrefix
            })
        } else {
            None
        };
        let mut configured = Vec::new();
        let mut defaults = Vec::new();
        for &(name, command, default) in BINDINGS {
            let value = keys.and_then(|table| table.get(name));
            if let Some(chords) = entries(value) {
                configured.extend(
                    chords
                        .into_iter()
                        .take(MAX_BINDINGS_PER_ACTION)
                        .filter_map(|chord| binding(command, chord)),
                );
            } else {
                defaults.extend(binding(command, default));
            }
        }
        for &(name, command, default) in NUMBERED {
            let value = keys.and_then(|table| table.get(name));
            let (chords, bindings) = match entries(value) {
                Some(chords) => (chords, &mut configured),
                None => (default.to_vec(), &mut defaults),
            };
            for chord in chords.into_iter().take(MAX_BINDINGS_PER_ACTION) {
                if chord.split('+').any(|part| part.trim() == "1..9") {
                    for digit in 1..=9 {
                        let expanded = chord.replace("1..9", &digit.to_string());
                        bindings.extend(binding(command(digit), &expanded));
                    }
                } else if let Some(mut binding) = binding(command(1), chord)
                    && let Ok(digit @ 1..=9) = binding.key.key.parse::<u8>()
                {
                    binding.command = command(digit);
                    bindings.push(binding);
                }
            }
        }
        configured.extend(defaults);
        Self {
            prefixes,
            bindings: configured,
            fallback,
            mods: mods::Overrides::read(keys),
        }
    }

    fn prefix(&self, key: &Keystroke) -> bool {
        self.prefixes.iter().any(|(prefix, _)| matches(prefix, key))
    }

    fn command(&self, key: &Keystroke, prefixed: bool) -> Option<Command> {
        self.bindings
            .iter()
            .find(|binding| binding.prefixed == prefixed && matches(&binding.key, key))
            .map(|binding| binding.command)
    }
}

fn entries(value: Option<&toml::Value>) -> Option<Vec<&str>> {
    match value? {
        toml::Value::String(value) => Some(vec![value]),
        toml::Value::Array(values) => values.iter().map(toml::Value::as_str).collect(),
        _ => None,
    }
}

fn binding(command: Command, text: &str) -> Option<Binding> {
    let text = text.trim();
    let (prefixed, label) = text
        .strip_prefix("prefix+")
        .map_or((false, text), |key| (true, key));
    let key = parse_key(label)?;
    // Command belongs to the platform. Bare printable direct bindings
    // also stay in the pane so that ordinary typing is preserved.
    if key.modifiers.platform
        || (!prefixed
            && key.key.chars().count() == 1
            && !key.modifiers.control
            && !key.modifiers.alt)
    {
        return None;
    }
    Some(Binding {
        key,
        command,
        prefixed,
        label: label.to_owned(),
    })
}

fn parse_key(text: &str) -> Option<Keystroke> {
    let text = text.trim();
    // These characters can reorder or break a shortcut label from the host.
    if text.chars().any(|c| {
        c.is_control() || matches!(c, '\u{061c}' | '\u{200e}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
    }) {
        return None;
    }
    let (modifiers, name) = if text == "+" {
        ("", "+")
    } else if let Some(modifiers) = text.strip_suffix("++") {
        (modifiers, "+")
    } else {
        text.rsplit_once('+').unwrap_or(("", text))
    };
    let mut key = Keystroke {
        key: name.trim().to_ascii_lowercase(),
        ..Default::default()
    };
    for modifier in modifiers.split('+').filter(|_| !modifiers.is_empty()) {
        match modifier.trim().to_ascii_lowercase().as_str() {
            "ctrl" | "control" => key.modifiers.control = true,
            "shift" => key.modifiers.shift = true,
            "alt" | "option" | "meta" => key.modifiers.alt = true,
            "cmd" | "command" | "super" => key.modifiers.platform = true,
            _ => return None,
        }
    }
    let alias = match key.key.as_str() {
        "esc" => "escape",
        "return" => "enter",
        "bs" => "backspace",
        "backtab" => {
            key.modifiers.shift = true;
            "tab"
        }
        "minus" => "-",
        "comma" => ",",
        "period" => ".",
        "slash" => "/",
        "backslash" => "\\",
        "quote" => "'",
        "double_quote" | "double-quote" => "\"",
        "semicolon" => ";",
        "colon" => ":",
        "percent" => "%",
        "ampersand" => "&",
        "backtick" => "`",
        "plus" => "+",
        "space" | "tab" | "enter" | "escape" | "backspace" | "delete" | "insert" | "home"
        | "end" | "pageup" | "pagedown" | "left" | "right" | "up" | "down" => "",
        _ if key.key.chars().count() == 1 && !key.key.starts_with(char::is_control) => {
            key.modifiers.shift |= name.trim().starts_with(|c: char| c.is_ascii_uppercase());
            ""
        }
        _ if key
            .key
            .strip_prefix('f')
            .and_then(|n| n.parse::<u8>().ok())
            .is_some_and(|n| (1..=24).contains(&n)) =>
        {
            ""
        }
        _ => return None,
    };
    if !alias.is_empty() {
        key.key = alias.to_owned();
    }
    Some(key)
}

fn shifted_symbol(binding: &Keystroke) -> Option<char> {
    const BASE: &str = "`1234567890-=[]\\;',./";
    const SHIFTED: &str = "~!@#$%^&*()_+{}|:\"<>?";
    let [base] = binding.key.as_bytes() else {
        return None;
    };
    if !binding.modifiers.shift {
        return None;
    }
    BASE.bytes()
        .zip(SHIFTED.bytes())
        .find_map(|(key, shifted)| (key == *base).then_some(char::from(shifted)))
}

fn ui_key(binding: &Keystroke) -> Keystroke {
    // UIKit clears Shift on the resulting punctuation before dispatch.
    let mut key = binding.clone();
    if let Some(symbol) = shifted_symbol(binding) {
        key.key = symbol.into();
        key.modifiers.shift = false;
    }
    key
}

fn matches(binding: &Keystroke, key: &Keystroke) -> bool {
    if binding.key == key.key && binding.modifiers == key.modifiers {
        return true;
    }
    key.modifiers
        == (Modifiers {
            shift: false,
            ..binding.modifiers
        })
        && shifted_symbol(binding).is_some_and(|symbol| key.key.as_bytes() == [symbol as u8])
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Native,
    Terminal,
    Replay,
    Consume(Option<Command>),
}

/// Whether `command` moves or resizes: what one does several times in a row.
fn repeats(command: Command) -> bool {
    use Command::*;
    moves_pane(command)
        || matches!(
            command,
            NextPane
                | PreviousPane
                | ResizeLeft
                | ResizeRight
                | ResizeUp
                | ResizeDown
                | NextTab
                | PreviousTab
                | NextWorkspace
                | PreviousWorkspace
                | NextAgent
                | PreviousAgent
        )
}

/// The pane moves an editor with splits has keys of its own for.
fn moves_pane(command: Command) -> bool {
    use Command::*;
    matches!(command, FocusLeft | FocusRight | FocusUp | FocusDown)
}

/// What a bare key does in resize mode, as in Herdr.
fn resizes(key: &Keystroke) -> Option<Command> {
    if key.modifiers != Modifiers::default() {
        return None;
    }
    Some(match key.key.as_str() {
        "h" | "left" => Command::ResizeLeft,
        "j" | "down" => Command::ResizeDown,
        "k" | "up" => Command::ResizeUp,
        "l" | "right" => Command::ResizeRight,
        _ => return None,
    })
}

/// Keys that act without the prefix after it was used.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    /// The bindings that repeat, until then.
    Repeat(Instant),
    /// h, j, k, l and the arrows, until another key.
    Resize,
}

/// What besides the bindings decides where a key goes.
struct Rules<'a> {
    now: Instant,
    /// Settings › Shortcuts › After the prefix: moves repeat.
    repeat: bool,
    /// Whether the focused program gets the pane moves bound without the
    /// prefix. Asked only for such a key.
    program_moves: &'a dyn Fn() -> bool,
}

#[derive(Default)]
pub(crate) struct Prefix {
    armed: Option<Keystroke>,
    mode: Option<Mode>,
}

impl Prefix {
    pub(crate) fn clear(&mut self) {
        self.armed = None;
        self.mode = None;
    }

    /// What `key` does in the mode the last prefix left, if it stays in it.
    fn stays(&self, profile: &Profile, key: &Keystroke, now: Instant) -> Option<Command> {
        match self.mode? {
            Mode::Resize => resizes(key),
            Mode::Repeat(until) if now < until => {
                profile.command(key, true).filter(|c| repeats(*c))
            }
            Mode::Repeat(_) => None,
        }
    }

    /// A key was used: the mode it leaves for the next one.
    fn ran(&mut self, command: Command, rules: &Rules<'_>) -> Route {
        if command == Command::ResizeMode {
            self.mode = Some(Mode::Resize);
            return Route::Consume(None);
        }
        if rules.repeat && repeats(command) {
            self.mode = Some(Mode::Repeat(rules.now + REPEAT));
        }
        Route::Consume(Some(command))
    }

    #[cfg(test)]
    fn route(
        &mut self,
        profile: &Profile,
        prefixes: &Profile,
        key: &Keystroke,
        held: bool,
    ) -> Route {
        let rules = Rules {
            now: Instant::now(),
            repeat: false,
            program_moves: &|| false,
        };
        self.route_by(profile, prefixes, key, held, &rules)
    }

    fn route_by(
        &mut self,
        profile: &Profile,
        prefixes: &Profile,
        key: &Keystroke,
        held: bool,
        rules: &Rules<'_>,
    ) -> Route {
        if key.modifiers.platform {
            self.clear();
            return Route::Terminal;
        }
        if held {
            return Route::Terminal; // Earlier app-owned presses are fenced by the key handler.
        }
        if let Some(command) = self.stays(profile, key, rules.now) {
            if let Some(Mode::Repeat(until)) = &mut self.mode {
                *until = rules.now + REPEAT;
            }
            return Route::Consume(Some(command));
        }
        // Any other key ends the mode. The keys that end Herdr's resize mode
        // do only that; the rest go on as if there had been none.
        if self.mode.take() == Some(Mode::Resize)
            && (matches!(key.key.as_str(), "escape" | "enter")
                || profile.command(key, true) == Some(Command::ResizeMode))
        {
            return Route::Consume(None);
        }
        if let Some(armed) = self.armed.take() {
            return if matches(&armed, key) {
                Route::Replay
            } else {
                match profile.command(key, true) {
                    Some(command) => self.ran(command, rules),
                    None => Route::Consume(None),
                }
            };
        }
        if prefixes.prefix(key) {
            self.armed = Some(key.clone());
            return Route::Consume(None);
        }
        match profile.command(key, false) {
            Some(command) if moves_pane(command) && (rules.program_moves)() => Route::Terminal,
            Some(Command::ResizeMode) => self.ran(Command::ResizeMode, rules),
            Some(command) => Route::Consume(Some(command)),
            None => Route::Terminal,
        }
    }
}

#[cfg(test)]
mod input_paths;
#[cfg(test)]
mod modes_tests;
#[cfg(test)]
mod tests;
