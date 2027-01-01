//! The screen that Settings › Sidebar calls "New": the design the UX lab
//! proposes. Another winner replaces it here and nowhere else; the lab test
//! `ux_lab::switch` holds these values against the design file `NEW_SCREEN`.
use super::{Alert, Design, HostList, Inbox, Labels, QuestionForm};

/// Its file in scripts/ux-lab/designs.
#[cfg(all(test, ux_lab))]
#[allow(dead_code, reason = "a laboratory without its own tests reads none")]
pub(crate) const NEW_SCREEN: &str = "facts-at-one-place.json";

impl Design {
    pub(crate) fn new_screen() -> Self {
        Self {
            inbox: Inbox::Dock,
            answer_on_card: true,
            button_height: 56.,
            oldest_first: true,
            question_form: QuestionForm::Facts,
            question_lines: 0,
            question_size: 15.,
            labels: Labels::Whole,
            risk_mark: true,
            alert: Alert::SoundAndFlash,
            status_events: true,
            guard_ms: 600,
            quiet_keyboard: true,
            host_list: HostList::Rows,
            agent_back: true,
            ..Self::default()
        }
    }
}
