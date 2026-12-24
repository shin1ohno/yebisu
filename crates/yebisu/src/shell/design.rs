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
    /// Answers under the shown terminal while its agent waits.
    pub(crate) answer_pad: bool,
    /// Height of the pad's buttons.
    pub(crate) pad_button: f32,
    /// One choice per line; off, side by side while every label fits.
    pub(crate) pad_stacked: bool,
    /// The pad's room stays free while the shown agent works, so that the
    /// terminal keeps its size when a question comes.
    pub(crate) pad_keeps_room: bool,
    /// Short replies the pad offers to a question without choices.
    pub(crate) pad_replies: Vec<String>,
    /// An agent that waits opens without the software keyboard.
    pub(crate) quiet_keyboard: bool,
    /// Above the terminal: who is shown, and how many wait.
    pub(crate) pane_title: bool,
    /// The title's own way to the agent that waits longest.
    pub(crate) title_next: bool,
    /// One tap back to the agent shown before, in the title.
    pub(crate) agent_back: bool,
    /// Keys and palette rows for the next and previous agent and for answers.
    pub(crate) agent_keys: bool,
    /// How long the answered agent stays before the next one opens, ms.
    pub(crate) advance_pause_ms: u64,
    /// Keys are dropped this long once the next agent is on the screen, ms.
    pub(crate) advance_hold_ms: u64,
    /// The next agent opens once the choices leave the screen, before the
    /// host reports that the agent works again.
    pub(crate) advance_on_screen: bool,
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
            answer_pad: false,
            pad_button: 52.,
            pad_stacked: false,
            pad_keeps_room: false,
            pad_replies: ["続けて", "はい", "テストを直して"].map(Into::into).into(),
            quiet_keyboard: false,
            pane_title: false,
            title_next: false,
            agent_back: false,
            agent_keys: false,
            advance_pause_ms: 700,
            advance_hold_ms: 500,
            advance_on_screen: false,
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

    /// The line above the terminal; whatever changes the shown agent by
    /// itself, or goes back, says there who is shown.
    pub(crate) fn has_title(&self) -> bool {
        self.pane_title || self.auto_advance || self.agent_back
    }

    /// Whether a part around the terminal follows the shown agent.
    pub(crate) fn follows_shown(&self) -> bool {
        self.answer_pad || self.quiet_keyboard || self.has_title() || self.agent_keys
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
