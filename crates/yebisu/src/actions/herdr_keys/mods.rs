//! A mod's own default keys, below every binding of the host and only where
//! programs in a terminal expect none.
//!
//! The person's `[keys]` win: a chord bound there stays with its command,
//! and `"mod:<mod>.<action>"` gives the action other chords, or none with
//! `"none"`. Prefixed chords stay the host's alone.
use super::{
    HostKeys, MAX_BINDINGS_PER_ACTION, Profile, binding, entries, matches, shifted_symbol,
};
use crate::{mod_view::ModKey, terminal_view::TerminalView};
use gpui::Keystroke;
use sheprd_commands::Command;
use std::collections::BTreeMap;

const MOD: &str = "mod:";
/// The keys one mod may bring along.
const KEYS: usize = 64;

/// The chords the person gave to actions of mods.
#[derive(Debug, Default)]
pub(super) struct Overrides(BTreeMap<String, Vec<String>>);

impl Overrides {
    pub(super) fn read(keys: Option<&toml::Table>) -> Self {
        let own = keys.into_iter().flatten().filter_map(|(name, value)| {
            let name = name.strip_prefix(MOD)?;
            let chords = entries(Some(value))?.into_iter();
            let chords = chords.take(MAX_BINDINGS_PER_ACTION).map(str::to_owned);
            Some((name.to_owned(), chords.collect()))
        });
        Self(own.collect())
    }
}

/// Whether `key` is one a mod may take by itself: Control with Shift or
/// Option. Ctrl-C, Escape, Enter, Option and the F keys are the terminal's,
/// and so is Control with a shifted sign, as ctrl+_ is undo in a shell.
fn spare(key: &Keystroke) -> bool {
    let held = key.modifiers;
    let sign = key.key.chars().count() == 1 && !key.key.starts_with(char::is_alphanumeric);
    held.control && (held.alt || held.shift && !sign && shifted_symbol(key).is_none())
}

/// Whether `chord` is bound without a prefix, and `key` presses it.
fn presses(chord: &str, key: &Keystroke) -> bool {
    // The command is not used: only how a chord reads is the same.
    binding(Command::Keybinds, chord)
        .is_some_and(|bound| !bound.prefixed && matches(&bound.key, key))
}

impl Profile {
    /// The action of mod `id` that `key` runs, by its name.
    pub(super) fn mod_action(&self, key: &Keystroke, id: &str, keys: &[ModKey]) -> Option<String> {
        if self.prefix(key) || self.command(key, false).is_some() {
            return None;
        }
        let runs = |bound: &&ModKey| {
            let own = self.mods.0.get(&format!("{id}.{}", bound.action));
            own.map_or_else(
                || spare(key) && presses(&bound.chord, key),
                |chords| chords.iter().any(|chord| presses(chord, key)),
            )
        };
        let found = keys.iter().take(KEYS).find(runs)?;
        Some(found.action.clone())
    }
}

impl HostKeys {
    /// `Profile::mod_action` with the keys of the connected host.
    pub(crate) fn mod_action(
        &self,
        terminal: &TerminalView,
        server: bool,
        key: &Keystroke,
        id: &str,
        keys: &[ModKey],
    ) -> Option<String> {
        if keys.is_empty() {
            return None;
        }
        self.effective(terminal, server).mod_action(key, id, keys)
    }
}
