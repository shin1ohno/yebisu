//! Which design of the supervising surfaces is drawn.
//!
//! `Design::default()` is the app of commit 2c5fd08: every field off or at
//! the value the canvas gives. The UX lab (docs/ux-lab.md) sets other values
//! at run time, so that a thousand whole-app designs need one build. A
//! design never changes what is sent to a host, only what is drawn, where,
//! and which checked action a control starts.
use std::sync::{Mutex, PoisonError};

/// Where the waiting agents' questions are shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum Inbox {
    /// Only as rows of AGENTS.
    #[default]
    None,
    /// Cards at the top of the sidebar.
    Sidebar,
    /// Cards over the terminal column while agents wait.
    Main,
}

/// The summary of what happened since the owner last looked (`digest`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum Digest {
    #[default]
    Off,
    /// Only when its control is pressed.
    Asked,
    /// Also by itself, after the owner was away for `digest_after_min`.
    OnReturn,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(default, deny_unknown_fields))]
pub(crate) struct Design {
    pub(crate) inbox: Inbox,
    /// Answer buttons on the cards.
    pub(crate) answer_on_card: bool,
    /// Lines of the question a card shows.
    pub(crate) question_lines: usize,
    pub(crate) question_size: f32,
    pub(crate) button_height: f32,
    /// Buttons below each other, each with its whole label.
    pub(crate) stacked_buttons: bool,
    /// The longest-waiting agent first, and no row moves while others arrive.
    pub(crate) oldest_first: bool,
    /// AGENTS above HOSTS.
    pub(crate) agents_first: bool,
    /// Taps on a card are ignored this long after the cards moved, ms.
    pub(crate) guard_ms: u64,
    /// "3 waiting · Next" above the status bar and in the compact bar.
    pub(crate) next_bar: bool,
    /// After an answer in the terminal, the next waiting agent opens.
    pub(crate) auto_advance: bool,
    /// What waits, failed and finished since the last look, on one page.
    pub(crate) digest: Digest,
    pub(crate) digest_after_min: u64,
    /// Questions beside results in a window wide enough for two columns.
    pub(crate) digest_columns: bool,
    /// "6 left · Next" while the agents of the summary are gone through.
    pub(crate) digest_walk: bool,
    /// One search for agents, spaces and hosts, drawn here at every width,
    /// in place of the native panel that filters the sidebar.
    pub(crate) finder: bool,
    /// Agents of a host whose link was lost stay in the lists, greyed.
    pub(crate) keep_lost: bool,
    /// "Not live since 09:41 · Reconnect" over an old terminal picture.
    pub(crate) stale_notice: bool,
    /// "New" on agents that finished or failed since they were last shown.
    pub(crate) new_marks: bool,
}

impl Default for Design {
    fn default() -> Self {
        Self {
            inbox: Inbox::None,
            answer_on_card: false,
            question_lines: 2,
            question_size: super::style::text::BASE,
            button_height: super::style::metric::TOUCH,
            stacked_buttons: false,
            oldest_first: false,
            agents_first: false,
            guard_ms: 350,
            next_bar: false,
            auto_advance: false,
            digest: Digest::Off,
            digest_after_min: 30,
            digest_columns: false,
            digest_walk: false,
            finder: false,
            keep_lost: false,
            stale_notice: false,
            new_marks: false,
        }
    }
}

impl Design {
    /// Whether waiting terminals are read before they are opened.
    pub(crate) fn reads_questions(&self) -> bool {
        self.inbox != Inbox::None
    }

    /// Whether anything needs to know what each agent did since it was last
    /// shown, or what a lost host last reported (`digest::Smoke::digest_tick`).
    pub(crate) fn remembers_agents(&self) -> bool {
        self.digest != Digest::Off
            || self.finder
            || self.keep_lost
            || self.stale_notice
            || self.new_marks
    }
}

static CURRENT: Mutex<Option<Design>> = Mutex::new(None);

pub(crate) fn current() -> Design {
    let current = CURRENT.lock().unwrap_or_else(PoisonError::into_inner);
    current.clone().unwrap_or_default()
}

/// The lab chooses a design before the app starts.
#[cfg(test)]
pub(crate) fn choose(design: Design) {
    *CURRENT.lock().unwrap_or_else(PoisonError::into_inner) = Some(design);
}
