//! The records herdr-core sends. Its interface only grows, so unknown fields
//! and words are accepted.

use crate::herdr::label;
use serde::Deserialize;
use std::collections::BTreeMap;
use yebisu_bell_core::{card, text};

/// `hello`, the fields used here.
#[derive(Clone, Debug, Deserialize)]
pub struct Hello {
    pub core: CoreInfo,
    pub generation: u32,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CoreInfo {
    /// Permanent; reset only when the core's state is wiped.
    pub id: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct List {
    #[serde(default)]
    pub terminals: Vec<Terminal>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct Terminal {
    /// `t7` here, `box/t7` on a machine this core added.
    pub address: String,
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cols: u16,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub foreground: Option<Foreground>,
    #[serde(default)]
    pub name: Option<String>,
    /// The process this terminal was started with.
    #[serde(default)]
    pub pid: Option<i32>,
    /// The program's other reports by their own names.
    #[serde(default)]
    pub records: BTreeMap<String, Status>,
    #[serde(default)]
    pub rows: u16,
    /// `live` or `finished`.
    #[serde(default)]
    pub state: String,
    #[serde(default)]
    pub status: Option<Status>,
    /// When the state last changed.
    #[serde(default)]
    pub status_ms: Option<u64>,
}

impl Terminal {
    /// What the program says it does: its main report, else a part of it that
    /// is blocked, such as a trust dialog before the main one starts.
    pub fn effective(&self) -> Option<&Status> {
        self.status.as_ref().or_else(|| {
            self.records
                .values()
                .find(|status| status.state == "blocked")
        })
    }

    /// The name of the agent that runs here, if one does.
    pub fn agent(&self) -> Option<String> {
        let status = self.effective();
        let foreground = self.foreground.as_ref();
        // The core forgets a report when the terminal's first program is a
        // shell and gets its turn again, but not for a shell inside that one.
        if foreground.is_some_and(|program| label::waits_for_commands(&program.name, &program.argv))
        {
            return None;
        }
        let running = foreground.map_or_else(
            || label::of_command("", &self.argv),
            |program| label::of_command(&program.name, &program.argv),
        );
        let said = status.map_or("", |status| status.app.as_str());
        if let Some(name) = running.or_else(|| label::known(said)) {
            return Some(name.to_owned());
        }
        // Any program that reports what it does counts as an agent.
        status?;
        let name = [said, foreground.map_or("", |program| &program.name)]
            .into_iter()
            .find(|name| !name.trim().is_empty())
            .unwrap_or("agent");
        Some(text::cut(&text::clean_line(name), card::MAX_NAME).0)
    }
}

/// What runs in a terminal now.
#[derive(Clone, Debug, Deserialize)]
pub struct Foreground {
    #[serde(default)]
    pub argv: Vec<String>,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub name: String,
    /// The process that leads the group in front.
    #[serde(default)]
    pub pid: i32,
}

/// One OSC 7501 report, in the program's own words.
#[derive(Clone, Debug, Default, Deserialize)]
pub struct Status {
    #[serde(default)]
    pub app: String,
    #[serde(default)]
    pub kind: Option<String>,
    #[serde(default)]
    pub msg: String,
    /// `idle`, `working`, `done`, `blocked` or `error`.
    pub state: String,
    #[serde(default)]
    pub title: String,
}

/// One notification of a subscription.
#[derive(Clone, Debug, Deserialize)]
pub struct Notice {
    #[serde(default)]
    pub method: String,
    #[serde(default)]
    pub params: Change,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Change {
    #[serde(default, rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub terminal: String,
}
