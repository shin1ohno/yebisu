//! Which design of the supervising surfaces is drawn.
//!
//! `Design::default()` is the app of commit 2c5fd08: every field off or at
//! the value the canvas gives. The UX lab (docs/ux-lab.md) sets other values
//! at run time, so that a thousand whole-app designs need one build. A
//! design never changes what is sent to a host, only what is drawn, where,
//! and which checked action a control starts.
//!
//! In the app two designs can be drawn, the default and `new_screen`;
//! Settings › Sidebar chooses, and `switch` changes them at run time.
use crate::settings::screen_design::ScreenDesign;
use gpui::{div, prelude::*, px};
#[cfg(test)]
use std::sync::{Mutex, PoisonError};

pub(crate) mod new_screen;
pub(crate) mod switch;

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
    /// "Allow", "Always allow" with its scope, "Deny" for the answers of
    /// known permission prompts, always at the same places; `Clause` for the
    /// others.
    Verb,
}

/// How a permission question of a known program is shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum QuestionForm {
    /// As the terminal writes it.
    #[default]
    Whole,
    /// What the agent wants to do, the command or file, the folder and every
    /// line that is not one of the known fixed ones (`core/ask/facts.rs`).
    Facts,
}

/// What an agent of Herdr 2 that begins to wait does while the app is open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(all(test, ux_lab), derive(serde::Deserialize, serde::Serialize))]
#[cfg_attr(all(test, ux_lab), serde(rename_all = "snake_case"))]
pub(crate) enum Alert {
    #[default]
    None,
    /// The request sound, under the settings for sounds.
    Sound,
    /// Also a short flash of the place where its question stands.
    SoundAndFlash,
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
    pub(crate) question_form: QuestionForm,
    /// Size of the command or file in the facts form.
    pub(crate) subject_size: f32,
    /// What the agent says of its command stands above everything else, and not
    /// between the folder and the command.
    pub(crate) reason_first: bool,
    /// A command that destroys or publishes says so in words and colour.
    pub(crate) risk_mark: bool,
    pub(crate) alert: Alert,
    /// The list of statuses is read as soon as a host tells of a change, not
    /// only once a second.
    pub(crate) status_events: bool,
    /// An agent opened from a list shows its whole tab with its pane focused,
    /// not that pane alone.
    pub(crate) whole_tab: bool,
    /// Agents that ask the very same thing share a card, and one tap answers
    /// those it lists (`attention/together.rs`).
    pub(crate) same_once: bool,
    /// The card of a link in a terminal stays while its pane shows that link,
    /// and not only until any pane changes (`terminal_links/steady.rs`).
    pub(crate) steady_link: bool,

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
    /// Only the middle 14 points of rows and buttons take a finger.
    pub(crate) tiny_targets: bool,
}

/// The part of a row or button that `tiny_targets` leaves to the finger.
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
            card: Card::Full,
            labels: Labels::Whole,
            first_wider: false,
            on_screen: OnScreen::Mark,
            leave_at_once: false,
            linger_ms: 0,
            undo_ms: 0,
            cut_answers: false,
            two_columns: false,
            question_form: QuestionForm::Whole,
            subject_size: 17.,
            reason_first: false,
            risk_mark: false,
            alert: Alert::None,
            status_events: false,
            whole_tab: false,
            same_once: false,
            steady_link: false,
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
            && (self.inbox != Inbox::None
                || self.next_bar
                || self.ask_on_row
                || self.counts
                || self.alert != Alert::None)
    }

    /// Strips that take a finger and do nothing, over all but the middle of a
    /// row or button `points` high: `tiny_targets` looks like any other
    /// design and is hard to hit. The parent is `relative`.
    pub(crate) fn dead_edges(&self, points: f32) -> Vec<gpui::AnyElement> {
        if !self.tiny_targets {
            return Vec::new();
        }
        let strip = || {
            div()
                .absolute()
                .left_0()
                .right_0()
                .block_mouse_except_scroll()
        };
        let edge = px(((points - TINY) / 2.).max(0.));
        vec![
            strip().top_0().h(edge).into_any_element(),
            strip().bottom_0().h(edge).into_any_element(),
        ]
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

/// The design the lab chose; then Settings changes nothing.
#[cfg(test)]
static CHOSEN: Mutex<Option<Design>> = Mutex::new(None);

#[cfg(test)]
fn chosen() -> Option<Design> {
    let chosen = CHOSEN.lock().unwrap_or_else(PoisonError::into_inner);
    chosen.clone()
}

#[cfg(not(test))]
const fn chosen() -> Option<Design> {
    None
}

/// The design that is drawn now.
pub(crate) fn current() -> Design {
    chosen().unwrap_or_else(|| match switch::screen() {
        ScreenDesign::AsBefore => Design::default(),
        ScreenDesign::New => Design::new_screen(),
    })
}

/// Whether Settings decides what is drawn.
pub(crate) fn follows_settings() -> bool {
    chosen().is_none()
}

/// The lab chooses a design before the app starts, or leaves it to Settings
/// with `None`.
#[cfg(test)]
pub(crate) fn choose(design: impl Into<Option<Design>>) {
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = design.into();
}
