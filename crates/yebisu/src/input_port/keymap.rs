//! The app's shortcuts, in one place: what a press means where the cursor is.
use super::{wire, world::Surface};
use crate::{
    actions::herdr_keys::{HostKeys, Route as Herdr},
    app::Smoke,
    terminal_view::TerminalView,
    text_scale::Step,
};
use gpui::Keystroke;
use std::sync::LazyLock;
use yebisu_input::{Core, Keymap, Route, Stroke, Where};

/// What a shortcut asks the app for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum AppCommand {
    /// A catalog command, from a Herdr key binding or an iPad ⌘ shortcut.
    Catalog {
        command: sheprd_commands::Command,
        herdr: bool,
    },
    CloseLinkCard,
    CloseNewSpace,
    ClosePalette,
    CloseSettings,
    Copy {
        one_line: bool,
    },
    DismissRename,
    OpenSettings,
    Palette,
    Paste {
        image: bool,
    },
    Zoom(Step),
}

/// The palette's own chords, in both shortcut styles.
static PALETTE: LazyLock<Vec<Keystroke>> = LazyLock::new(|| {
    ["cmd-shift-p", "cmd-/"]
        .iter()
        .filter_map(|chord| Keystroke::parse(chord).ok())
        .collect()
});

fn is_palette_chord(key: &Keystroke) -> bool {
    PALETTE
        .iter()
        .any(|chord| chord.key == key.key && chord.modifiers == key.modifiers)
}

pub(crate) fn is_settings_shortcut(key: &Keystroke) -> bool {
    key.key == "," && key.modifiers.platform && key.modifiers.number_of_modifiers() == 1
}

/// Copy and Paste of the terminal. With the Herdr key bindings only ⌘ alone.
fn clipboard(key: &Keystroke, herdr_style: bool) -> Option<AppCommand> {
    let held = key.modifiers;
    if !held.platform
        || held.control
        || held.function
        || (herdr_style && held.number_of_modifiers() != 1)
    {
        return None;
    }
    match key.key.as_str() {
        "v" if !held.alt => Some(AppCommand::Paste { image: held.shift }),
        "c" if !held.shift => Some(AppCommand::Copy { one_line: held.alt }),
        _ => None,
    }
}

/// The app's state the shortcuts depend on, borrowed for one event.
pub(crate) struct Keys<'a> {
    host_keys: &'a mut HostKeys,
    terminal: &'a TerminalView,
    top: Option<Surface>,
    /// The Herdr key bindings are on, and their context is there.
    herdr_style: bool,
    herdr_ready: bool,
    server_keys: bool,
    /// "Command: Ctrl" with "Shortcuts: Terminal priority": ⌘ is the
    /// terminal's.
    masked: bool,
    link_card: bool,
}

impl Keys<'_> {
    /// The shortcuts of every surface.
    fn everywhere(&self, key: &Keystroke) -> Option<Route<AppCommand>> {
        if is_settings_shortcut(key) {
            return Some(if self.top == Some(Surface::Settings) {
                Route::Swallow
            } else {
                Route::Run(AppCommand::OpenSettings)
            });
        }
        if self.masked && self.top.is_none() {
            return None;
        }
        Step::for_key(key).map(|step| Route::Run(AppCommand::Zoom(step)))
    }

    fn at_terminal(&mut self, key: &Keystroke) -> Route<AppCommand> {
        if self.link_card && key.key == "escape" {
            return Route::Run(AppCommand::CloseLinkCard);
        }
        if !self.masked
            && crate::actions::catalog_context_available(self.terminal)
            && is_palette_chord(key)
        {
            return Route::Run(AppCommand::Palette);
        }
        let route = self
            .host_keys
            .route(self.terminal, self.herdr_ready, self.server_keys, key);
        match route {
            Herdr::Consume(None) => return Route::Swallow,
            Herdr::Consume(Some(command)) => {
                return Route::Run(AppCommand::Catalog {
                    command,
                    herdr: true,
                });
            }
            Herdr::Replay => return Route::Type,
            Herdr::Native | Herdr::Terminal => {}
        }
        if self.masked {
            return Route::Type;
        }
        if let Some(command) = clipboard(key, self.herdr_style) {
            return Route::Run(command);
        }
        if route == Herdr::Terminal || self.herdr_style {
            return Route::Type;
        }
        crate::actions::shortcut_candidate(self.terminal, self.masked, key).map_or(
            Route::Type,
            |command| {
                Route::Run(AppCommand::Catalog {
                    command,
                    herdr: false,
                })
            },
        )
    }
}

impl Keymap for Keys<'_> {
    type Command = AppCommand;

    fn route(&mut self, at: Where, stroke: &Stroke) -> Route<AppCommand> {
        let key = wire::keystroke(stroke);
        if let Some(route) = self.everywhere(&key) {
            self.disarm();
            return route;
        }
        match (at, self.top) {
            (Where::Terminal, _) => self.at_terminal(&key),
            (Where::Nowhere, Some(Surface::Settings)) if key.key == "escape" => {
                Route::Run(AppCommand::CloseSettings)
            }
            (Where::Nowhere, Some(Surface::NewSpace)) if key.key == "escape" => {
                Route::Run(AppCommand::CloseNewSpace)
            }
            (_, Some(Surface::Palette)) if is_palette_chord(&key) => {
                Route::Run(AppCommand::ClosePalette)
            }
            // The field closed under the person (#270).
            (Where::Nowhere, Some(Surface::Rename))
                if matches!(key.key.as_str(), "enter" | "escape") =>
            {
                Route::Run(AppCommand::DismissRename)
            }
            (Where::Field(_) | Where::Nowhere, _) => Route::Type,
        }
    }
    fn armed(&self) -> bool {
        self.host_keys.armed()
    }
    fn disarm(&mut self) {
        self.host_keys.clear_press();
    }
}

impl Smoke {
    /// Runs `run` on the core with the shortcuts of this moment.
    pub(super) fn with_core<R>(
        &mut self,
        run: impl FnOnce(&mut Core<crate::input_target::Target>, &mut Keys<'_>) -> R,
    ) -> R {
        let mut keys = Keys {
            top: self.top_surface(),
            herdr_style: self.actions.herdr_prefix,
            herdr_ready: self.herdr_prefix_context(),
            server_keys: self.actions.use_server_keybindings,
            masked: crate::actions::command_priority_masked(&self.terminal, &self.actions),
            link_card: self.terminal.url_actions.card.is_some(),
            host_keys: &mut self.actions.host_keys,
            terminal: &self.terminal,
        };
        run(&mut self.input_port.core, &mut keys)
    }

    /// Whether the Herdr key bindings can run now.
    pub(crate) fn herdr_prefix_context(&self) -> bool {
        self.actions.herdr_prefix
            && self.terminal.live.connected
            && !self.terminal.reconnect.suspended
            && !self.actions.palette.is_open()
            && self.terminal.navigating.is_none()
            && crate::actions::catalog_context_available(&self.terminal)
    }

    /// TEMPORARY, with `foreign`: a shortcut of every surface, pressed in a
    /// field that is not the core's yet.
    pub(super) fn shortcut_everywhere(&mut self, key: &Keystroke) -> Option<AppCommand> {
        self.with_core(|_, keys| match keys.everywhere(key) {
            Some(Route::Run(command)) => Some(command),
            _ => None,
        })
    }
}
