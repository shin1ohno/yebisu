//! Reads the program in a listed Herdr 2 terminal and the count its labels ask
//! to show, for its `kin::Fact`. Every text is the host's: bounded,
//! one line, and nothing at all when it does not read as what it should be.
use super::{Session, SessionList, kin::Facts, running::base, screen::Screen};
use sheprd_backend::TerminalId;
use sheprd_core_client::wire::Terminal;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, PoisonError},
};

/// A program (`hc label`) asks for a small count beside its agent
/// (herdr-app issue 214).
const COUNT_LABEL: &str = "badge.count";
const TONE_LABEL: &str = "badge.tone";
/// The longest program name kept, in characters.
const PROGRAM_CHARS: usize = 64;
/// The most ringing terminals kept between two looks.
const MAX_BELLS: usize = 32;
/// Programs that only run the script in their first argument.
const RUNNERS: [&str; 5] = ["bun", "deno", "node", "python", "python3"];

/// How a count is meant; `Plain` when the terminal names no known tone.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Tone {
    Blocked,
    Working,
    Done,
    #[default]
    Plain,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Count {
    pub(crate) value: u32,
    pub(crate) tone: Tone,
}

/// Tells the session which of the drawn panes `ids` rang since the last pass.
pub(super) fn ring(lists: &SessionList, screens: &mut [Screen], ids: &[TerminalId]) {
    for (screen, id) in screens.iter_mut().zip(ids) {
        if std::mem::take(&mut screen.bell) {
            let mut lists = lists.lock().unwrap_or_else(PoisonError::into_inner);
            if lists.rung.len() < MAX_BELLS {
                lists.rung.insert(id.as_str().to_owned());
            }
        }
    }
}

/// The name of the program that runs in the terminal now.
pub(super) fn program(terminal: &Terminal) -> Option<String> {
    let running = terminal.foreground.as_ref();
    let argv = running
        .map(|running| running.argv.as_slice())
        .filter(|argv| argv.first().is_some_and(|name| !name.is_empty()));
    let name = match (argv, running) {
        (Some([runner, script, ..]), _) if RUNNERS.contains(&base(runner)) => script,
        (Some([name, ..]), _) => name,
        (_, Some(running)) if !running.name.is_empty() => &running.name,
        _ => terminal.argv.first()?,
    };
    let name = base(name.trim());
    let fits = !name.is_empty()
        && name.chars().nth(PROGRAM_CHARS).is_none()
        && !name.chars().any(char::is_control);
    fits.then(|| name.to_owned())
}

/// The count its labels ask to show.
pub(super) fn count(labels: &BTreeMap<String, String>) -> Option<Count> {
    let text = labels.get(COUNT_LABEL)?;
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    let value = text.parse().ok().filter(|value| digits && *value > 0)?;
    let tone = match labels.get(TONE_LABEL).map(String::as_str) {
        Some("blocked") => Tone::Blocked,
        Some("working") => Tone::Working,
        Some("done") => Tone::Done,
        _ => Tone::Plain,
    };
    Some(Count { value, tone })
}

impl Session {
    /// The statuses the poll listed last; `None` before the first list.
    pub(crate) fn statuses(&self) -> Option<Vec<crate::shell::herdr2_frame::CoreStatus>> {
        self.statuses.latest()
    }

    /// The terminals whose bell rang since the last call.
    pub(crate) fn take_bells(&self) -> BTreeSet<String> {
        let mut lists = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::take(&mut lists.rung)
    }

    #[cfg(test)]
    pub(crate) fn ring_for_test(&self, address: &str) {
        let mut lists = self.sessions.lock().unwrap_or_else(PoisonError::into_inner);
        lists.rung.insert(address.to_owned());
    }

    /// The count of a tab: its terminals' together, in the most urgent tone.
    pub(crate) fn tab_count(facts: &Facts, panes: &[String]) -> Option<Count> {
        let counts = panes.iter().filter_map(|pane| facts.get(pane)?.count);
        counts.reduce(|a, b| Count {
            value: a.value.saturating_add(b.value),
            tone: if (a.tone as u8) <= (b.tone as u8) {
                a.tone
            } else {
                b.tone
            },
        })
    }

    /// The facts of the session on screen.
    pub(crate) fn own_facts(&self) -> Arc<Facts> {
        self.statuses.facts()
    }
}

#[cfg(test)]
#[path = "facts_tests.rs"]
mod tests;
