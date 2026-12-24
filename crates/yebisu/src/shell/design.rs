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
    /// One card under the terminal, always at the same place.
    Dock,
}

/// How much of a question a card shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum Card {
    /// Name, `question_lines` of the question, place, buttons.
    #[default]
    Full,
    /// Name and place on one line, the question's subject on the next.
    TwoLines,
    /// Name and subject beside the buttons.
    OneLine,
}

/// The words on an answer button.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum Labels {
    /// The option as the terminal writes it, wrapped.
    #[default]
    Whole,
    /// Its first clause, unless what is left out matters.
    Clause,
}

/// The card of the agent whose terminal is on the screen.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum OnScreen {
    /// As every other card, with an accent border.
    #[default]
    Mark,
    /// One line: its question is read in the terminal.
    Slim,
    Hide,
}

/// What the sidebar shows of the hosts.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum HostList {
    /// Every host with its spaces.
    #[default]
    Full,
    /// A line for each host; its spaces open under it.
    Rows,
    /// One line for all hosts; the list opens under it.
    Line,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(default, deny_unknown_fields))]
pub(crate) struct Design {
    pub(crate) inbox: Inbox,
    /// Answer buttons on the cards.
    pub(crate) answer_on_card: bool,
    /// Lines of the question a card shows; 0 shows all of it.
    pub(crate) question_lines: usize,
    pub(crate) question_size: f32,
    pub(crate) button_height: f32,
    /// Buttons below each other, each with its whole label.
    pub(crate) stacked_buttons: bool,
    /// The longest-waiting agent first: no row moves while others arrive, nor
    /// while a finger is on the list.
    pub(crate) oldest_first: bool,
    /// AGENTS above HOSTS.
    pub(crate) agents_first: bool,
    /// Taps on a card are ignored this long after the cards moved, ms.
    pub(crate) guard_ms: u64,
    /// "3 waiting · Next" above the status bar and in the compact bar.
    pub(crate) next_bar: bool,
    /// After an answer in the terminal, the next waiting agent opens.
    pub(crate) auto_advance: bool,

    // The cards (`attention/`).
    pub(crate) card: Card,
    pub(crate) labels: Labels,
    /// The first option gets the larger button.
    pub(crate) first_wider: bool,
    pub(crate) on_screen: OnScreen,
    /// A card leaves at the tap and comes back when the answer failed;
    /// otherwise it leaves once the key was typed.
    pub(crate) leave_at_once: bool,
    /// An answered card keeps its place this long, so that nothing moves, ms.
    pub(crate) linger_ms: u64,
    /// An answer waits this long for an Undo before it is typed, ms.
    pub(crate) undo_ms: u64,
    /// Answer buttons also beside a question the card shows only in part.
    /// Off, such a card offers to show all of it first.
    pub(crate) cut_answers: bool,
    /// Two columns of cards over a wide terminal column.
    pub(crate) two_columns: bool,

    // The sidebar, the rail and the compact window.
    /// Waiting, Failed, Finished, Working and Idle as sections with counts.
    pub(crate) by_need: bool,
    pub(crate) host_list: HostList,
    /// The question under the name of a waiting agent's row.
    pub(crate) ask_on_row: bool,
    pub(crate) row_height: f32,
    pub(crate) row_text: f32,
    /// How many wait: on the rail, its hosts and the compact Menu button.
    pub(crate) counts: bool,
    /// The compact drawer closes when a row opened an agent of the same host.
    pub(crate) drawer_closes: bool,

    // Designs that must lose (docs/ux-lab.md); never for a user.
    /// Waiting agents look like working ones.
    pub(crate) hidden_waiting: bool,
    /// Rows and buttons 14 points high.
    pub(crate) tiny_targets: bool,
}

/// The height of `tiny_targets`.
const TINY: f32 = 14.;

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
            card: Card::Full,
            labels: Labels::Whole,
            first_wider: false,
            on_screen: OnScreen::Mark,
            leave_at_once: false,
            linger_ms: 0,
            undo_ms: 0,
            cut_answers: false,
            two_columns: false,
            by_need: false,
            host_list: HostList::Full,
            ask_on_row: false,
            row_height: super::sidebar::AGENT_ROW_HEIGHT,
            row_text: super::style::text::BASE,
            counts: false,
            drawer_closes: false,
            hidden_waiting: false,
            tiny_targets: false,
        }
    }
}

impl Design {
    /// Whether waiting terminals are read before they are opened.
    pub(crate) fn reads_questions(&self) -> bool {
        !self.hidden_waiting
            && (self.inbox != Inbox::None || self.next_bar || self.ask_on_row || self.counts)
    }

    /// The height of a row or button that is `points` high in the design.
    pub(crate) fn height(&self, points: f32) -> f32 {
        if self.tiny_targets { TINY } else { points }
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
