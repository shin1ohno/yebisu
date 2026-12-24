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
#[cfg_attr(
    all(test, target_os = "linux"),
    derive(serde::Deserialize, serde::Serialize)
)]
#[cfg_attr(all(test, target_os = "linux"), serde(rename_all = "snake_case"))]
pub(crate) enum Inbox {
    /// Only as rows of AGENTS.
    #[default]
    None,
    /// Cards at the top of the sidebar.
    Sidebar,
    /// Cards over the terminal column while agents wait.
    Main,
}

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    all(test, target_os = "linux"),
    derive(serde::Deserialize, serde::Serialize)
)]
#[cfg_attr(all(test, target_os = "linux"), serde(default, deny_unknown_fields))]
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
        }
    }
}

impl Design {
    /// Whether waiting terminals are read before they are opened.
    pub(crate) fn reads_questions(&self) -> bool {
        self.inbox != Inbox::None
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
