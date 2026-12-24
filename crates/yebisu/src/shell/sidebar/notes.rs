//! What an AGENTS row shows beside its name and status: what the agent says,
//! a count its terminal asks for, and the wrapper that started it.
use super::{agent_icon::AgentIcon, model::AgentLine};
use crate::{
    core::{
        facts::{Count, Tone},
        kin::Fact,
    },
    hosts::HostName,
    shell::{
        style::{color, text, weight},
        text_size::TextPoints as _,
    },
};
use gpui::{Div, div, prelude::*, rgb};

/// The most a count shows.
const MOST: u32 = 99;
/// The marks of wrapped programs; none is the plain mark's ink.
const TINTS: [u32; 4] = [color::ACCENT, color::GREEN, color::YELLOW, color::UNREAD];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Notes {
    /// What the agent says about its state, on one line.
    pub(crate) says: Option<String>,
    pub(crate) count: Option<Count>,
    /// The name of the program when it is a variant of the agent it reports
    /// to be: `claude-work` for Claude Code (herdr-app issue 330).
    pub(crate) wrapper: Option<String>,
    /// The colour of its machine, with more than one (`machine`).
    pub(crate) machine: Option<u32>,
}

impl Notes {
    pub(crate) fn new(says: &str, app: &str, fact: Option<&Fact>) -> Self {
        let program = fact.map(|fact| fact.program.as_str());
        Self {
            says: Some(says.to_owned()).filter(|says| !says.is_empty()),
            count: fact.and_then(|fact| fact.count),
            wrapper: program
                .filter(|program| is_wrapper(program, app))
                .map(str::to_owned),
            machine: None,
        }
    }

    /// The colour of the agent's mark: a wrapper's own, the same every time.
    pub(crate) fn ink(&self) -> u32 {
        self.wrapper
            .as_ref()
            .map_or(super::agent_icon::INK, |name| {
                let sum = name.bytes().fold(0usize, |sum, byte| {
                    sum.wrapping_mul(31).wrapping_add(usize::from(byte))
                });
                TINTS[sum % TINTS.len()]
            })
    }
}

/// `<agent>-<word>`: another name for the agent, a version and a platform
/// (`codex-x86_64-linux`) are no wrapper.
fn is_wrapper(program: &str, app: &str) -> bool {
    let icon = AgentIcon::from_app(Some(app));
    let name = program.to_lowercase();
    if AgentIcon::of_program(&name).is_some() || !AgentIcon::ALL_KNOWN.contains(&icon) {
        return false;
    }
    let Some(rest) = name.strip_prefix(icon.label()) else {
        return false;
    };
    let platform = ["x86", "x64", "arm64", "aarch64", "linux", "darwin", "win"];
    rest.strip_prefix(['-', '_', '.']).is_some_and(|word| {
        word.starts_with(char::is_alphabetic)
            && !platform.iter().any(|platform| word.starts_with(platform))
    })
}

impl Count {
    pub(crate) fn text(self) -> String {
        if self.value > MOST {
            format!("{MOST}+")
        } else {
            self.value.to_string()
        }
    }

    pub(crate) fn ink(self) -> u32 {
        match self.tone {
            Tone::Blocked => color::RED,
            Tone::Working => color::YELLOW,
            Tone::Done => color::GREEN,
            Tone::Plain => color::MUTED,
        }
    }

    /// The count on the row or tab `of`.
    pub(crate) fn draw(self, of: &str) -> Div {
        let id = format!("{of}-count");
        div()
            .debug_selector(move || id)
            .flex_none()
            .text_points(text::SMALL)
            .font_weight(weight::BOLD)
            .text_color(rgb(self.ink()))
            .child(self.text())
    }
}

impl AgentLine {
    /// The second line of its row: what it says, its wrapper and its place.
    /// The Inbox puts the agent's words there itself.
    pub(crate) fn second_line(&self, host: &HostName, inbox: bool) -> String {
        let says = self.notes.says.clone().filter(|_| !inbox);
        let parts = says.into_iter().chain(self.notes.wrapper.clone());
        let mut parts = parts.collect::<Vec<_>>();
        parts.push(self.place(host));
        parts.join(" · ")
    }

    /// The row's spoken name.
    pub(crate) fn spoken(&self, host: &HostName) -> String {
        let mut spoken = super::accessibility_name(&self.row, host);
        if let Some(wrapper) = &self.notes.wrapper {
            spoken.push_str(&format!(", {wrapper}"));
        }
        if let Some(says) = &self.notes.says {
            spoken.push_str(&format!(", {says}"));
        }
        if let Some(count) = self.notes.count {
            spoken.push_str(&format!(", count {}", count.text()));
        }
        spoken
    }
}
