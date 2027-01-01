//! SH1-157 L1 (Q7, q7): the Input options and the Return policy in the
//! settings file, and since the design fidelity plan's Wave 0a the Sidebar
//! density (`sidebar_density.rs`). Each is a two-way choice stored by name.
//! A missing key (a file written before L1) or a name this build does not
//! know loads the default, never an error, so an old or newer file still
//! opens. A default value is not written, which keeps the file of an owner
//! who never changed these options identical to the one older builds wrote.
use super::Values;
use crate::input_geometry::TerminalMargin;
use serde_json::{Map, Value};

/// One stored two-way choice: `off` is the name for `false`, `on` for `true`.
pub(crate) struct Field {
    pub key: &'static str,
    pub off: &'static str,
    pub on: &'static str,
    pub default: bool,
    pub get: fn(&Values) -> bool,
    pub set: fn(&mut Values, bool),
}

impl Field {
    /// The stored value, or the default for a missing or unknown name.
    pub(crate) fn read(&self, document: &Value) -> bool {
        let Some(stored) = document.get(self.key) else {
            // A file written before L1.
            return self.default;
        };
        match stored.as_str() {
            Some(name) if name == self.on => true,
            Some(name) if name == self.off => false,
            // A name (or type) this build does not know.
            _ => self.default,
        }
    }

    fn write(&self, document: &mut Map<String, Value>, value: bool) {
        if value == self.default {
            document.remove(self.key);
        } else {
            let name = if value { self.on } else { self.off };
            document.insert(self.key.to_owned(), Value::from(name));
        }
    }
}

pub(crate) const CANDIDATES: Field = Field {
    key: "japanese_candidates",
    off: "clause",
    on: "caret",
    default: false,
    get: |v| v.caret_anchor,
    set: |v, on| v.caret_anchor = on,
};
pub(crate) const COMMAND_KEY: Field = Field {
    key: "command_key",
    off: "local",
    on: "ctrl",
    default: false,
    get: |v| v.command_control,
    set: |v, on| v.command_control = on,
};
pub(crate) const OPTION_KEY: Field = Field {
    key: "option_key",
    off: "native",
    on: "alt",
    default: false,
    get: |v| v.option_alt,
    set: |v, on| v.option_alt = on,
};
pub(crate) const RETURN_POLICY: Field = Field {
    key: "return_policy",
    off: "tap",
    on: "automatic",
    default: true,
    get: |v| v.reconnect_automatic,
    set: |v, on| v.reconnect_automatic = on,
};
/// Settings › Sidebar: whether closing a plain idle shell asks (F25).
pub(crate) const CLOSE_IDLE_SHELL: Field = Field {
    key: "close_idle_shell",
    off: "at-once",
    on: "ask",
    default: true,
    get: |v| v.ask_idle_shell,
    set: |v, on| v.ask_idle_shell = on,
};
/// Settings › Shortcuts: whether a tap shows its key (`shell/key_hint.rs`).
pub(crate) const KEY_HINTS: Field = Field {
    key: "key_hints",
    off: "off",
    on: "on",
    default: true,
    get: |v| v.key_hints,
    set: |v, on| v.key_hints = on,
};
/// Settings › Shortcuts: how long the Herdr prefix lasts (#53).
pub(crate) const PREFIX_REPEAT: Field = Field {
    key: "prefix_keys",
    off: "once",
    on: "repeat",
    default: false,
    get: |v| v.prefix_repeat,
    set: |v, on| v.prefix_repeat = on,
};
/// Settings › Shortcuts: who gets the pane keys in Vim (#679, #745).
pub(crate) const VIM_MOVES: Field = Field {
    key: "vim_pane_keys",
    off: "herdr",
    on: "vim",
    default: false,
    get: |v| v.vim_moves,
    set: |v, on| v.vim_moves = on,
};
/// Settings › Shortcuts: who gets Control-J (#1128).
pub(crate) const CONTROL_J: Field = Field {
    key: "control_j",
    off: "terminal",
    on: "input-method",
    default: false,
    get: |v| v.control_j_ime,
    set: |v, on| v.control_j_ime = on,
};
/// Settings › Input: whether a program that asks gets the clipboard
/// (`terminal_view/clipboard_reads.rs`).
const CLIPBOARD_READS: Field = Field {
    key: "clipboard_reads",
    off: "never",
    on: "allow",
    default: false,
    get: |v| v.clipboard_reads,
    set: |v, on| v.clipboard_reads = on,
};

/// Settings › Input: what Control-V does in a pane that runs an agent
/// (`terminal_controls/clipboard.rs`).
pub(crate) const CONTROL_V: Field = Field {
    key: "control_v",
    off: "paste",
    on: "program",
    default: false,
    get: |v| v.control_v_program,
    set: |v, on| v.control_v_program = on,
};

const SHORTCUT_STYLE: Field = Field {
    key: "shortcut_style",
    off: "ipad",
    on: "herdr-prefix",
    default: false,
    get: |v| v.herdr_prefix,
    set: |v, on| v.herdr_prefix = on,
};
const SERVER_KEYBINDINGS: Field = Field {
    key: "server_keybindings",
    off: "off",
    on: "on",
    default: true,
    get: |v| v.use_server_keybindings,
    set: |v, on| v.use_server_keybindings = on,
};

/// Settings › Fonts: the gap around the terminal's cells.
pub(crate) const TERMINAL_MARGIN: Field = Field {
    key: "terminal_margin",
    off: "standard",
    on: "narrow",
    default: false,
    get: |v| v.margin == TerminalMargin::Narrow,
    set: |v, on| {
        v.margin = if on {
            TerminalMargin::Narrow
        } else {
            TerminalMargin::Standard
        }
    },
};

const PANE_SHADOW: Field = Field {
    key: "pane_shadow",
    off: "none",
    on: "flat",
    default: false,
    get: |v| v.pane_shadow,
    set: |v, on| v.pane_shadow = on,
};

/// Every two-way choice the settings file stores, in edit-tracking order
/// (`Edited::choices` has one flag per entry).
pub(crate) const FIELDS: &[&Field] = &[
    &SHORTCUT_STYLE,
    &SERVER_KEYBINDINGS,
    &OPTION_KEY,
    &COMMAND_KEY,
    &CANDIDATES,
    &RETURN_POLICY,
    &super::feel::PAGE_KEYS,
    &super::feel::TERMINAL_TAP,
    &super::sidebar_density::SIDEBAR_DENSITY,
    &super::sidebar_view::SIDEBAR_VIEW,
    &super::sidebar_view::HOSTS_SECTION,
    &CLOSE_IDLE_SHELL,
    &TERMINAL_MARGIN,
    &crate::terminal_view::typing_pulse::TYPING_PULSE,
    &super::nav_order::NAV_ORDER,
    &super::after_copy::AFTER_COPY,
    &super::pictures::PICTURES,
    &KEY_HINTS,
    &PREFIX_REPEAT,
    &VIM_MOVES,
    &CONTROL_J,
    &CLIPBOARD_READS,
    &PANE_SHADOW,
    &super::terminal_look::CURSOR_BLINK,
    &super::terminal_look::TERMINAL_TEXT,
    &super::sidebar_look::OPEN_SIDEBAR,
    &super::sidebar_look::WORKING_AGENTS,
    &CONTROL_V,
];

/// Reads every field of `document` into `values`.
pub(super) fn load(document: &Value, values: &mut Values) {
    for field in FIELDS {
        (field.set)(values, field.read(document));
    }
}

/// Writes every field of `values` into `document`.
pub(super) fn save(document: &mut Map<String, Value>, values: &Values) {
    for field in FIELDS {
        field.write(document, (field.get)(values));
    }
}
