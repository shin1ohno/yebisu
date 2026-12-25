//! Resume an agent that a host restart ended (issue 288, `core/resume.rs`).
//!
//! The offer is the first row of the … menu while the focused pane has one,
//! and one line in the status bar says so once per pane. Nothing is typed
//! until the row is tapped. The agent keeps a row in AGENTS while it has an
//! offer; a tap there opens its pane.
use crate::{
    app::Smoke,
    core::resume::{Agent, Offers},
    shell::herdr2_frame::{CoreStatus, session::one_line},
    terminal::InputTarget,
    terminal_input::{Destination, GeneratedInput},
};
use gpui::{Context, KeyDownEvent, Keystroke, Modifiers};
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};
use sheprd_core_client::wire::{Status, StatusState};
use std::collections::BTreeSet;

/// The panes of one connection whose offer the status bar has announced.
#[derive(Debug, Default)]
pub(crate) struct ResumeOfferState {
    generation: u64,
    announced: BTreeSet<String>,
    /// The panes with something typed or pasted here since their last Return:
    /// the command would be added to it.
    lines: BTreeSet<String>,
    /// The pane the drawn row is for.
    pub(crate) row: Option<String>,
}

impl ResumeOfferState {
    /// The state of connection `generation`; another one's panes are others.
    fn of(&mut self, generation: u64) -> &mut Self {
        if self.generation != generation {
            *self = Self {
                generation,
                ..Default::default()
            };
        }
        self
    }

    /// `input` went to its pane.
    pub(crate) fn sent(&mut self, input: &GeneratedInput) {
        let InputTarget::Pane(pane) = &input.destination.target else {
            return;
        };
        let begun = match &input.event {
            ClientPaneInputEvent::TextCommit(text) => !text.ends_with(['\r', '\n']),
            // A shell keeps even its line breaks on the line.
            ClientPaneInputEvent::Paste(_) => true,
            ClientPaneInputEvent::Key { kind, .. } if *kind == ClientKeyKind::Release => return,
            ClientPaneInputEvent::Key {
                code, modifiers, ..
            } => !ends_line(code, *modifiers),
            ClientPaneInputEvent::Mouse { .. } => return,
        };
        if begun {
            self.begun(&input.destination);
        } else {
            self.of(input.destination.generation).lines.remove(pane);
        }
    }

    #[cfg(test)]
    pub(crate) fn has_begun(&self, pane: &str) -> bool {
        self.lines.contains(pane)
    }

    /// Something is on the line of the pane `at`.
    pub(crate) fn begun(&mut self, at: &Destination) {
        if let InputTarget::Pane(pane) = &at.target {
            self.of(at.generation).lines.insert(pane.clone());
        }
    }
}

/// Return, or Ctrl-C, which gives a new prompt.
fn ends_line(code: &ClientKeyCode, modifiers: u8) -> bool {
    const CONTROL: u8 = 1 << 1;
    match code {
        ClientKeyCode::Enter => modifiers == 0,
        ClientKeyCode::Char(c) => modifiers == CONTROL && c.eq_ignore_ascii_case(&'c'),
        _ => false,
    }
}

fn announcement(agent: Agent) -> String {
    let name = agent.name();
    format!("{name} ended when the host restarted · Resume is in the … menu")
}

/// `statuses` for the sidebar: a terminal with an offer reports nothing any
/// more, so its row would be gone. It is listed under Unknown, the last
/// group, in yebisu's own words. The inbox and the notifications read the
/// host's own statuses and never see it.
pub(crate) fn with_ended(mut statuses: Vec<CoreStatus>, offers: &Offers) -> Vec<CoreStatus> {
    let ended = offers.all();
    if ended.is_empty() {
        return statuses;
    }
    for entry in statuses.iter_mut().filter(|entry| entry.status.is_none()) {
        entry.status = ended.get(&entry.address).map(|agent| Status {
            app: agent.name().to_owned(),
            kind: None,
            msg: String::new(),
            progress: None,
            state: StatusState::Other,
            title: format!("{} ended, open to resume", agent.name()),
        });
    }
    statuses
}

impl Smoke {
    /// The focused pane of the drawn Herdr 2 tab and the agent it can
    /// continue.
    pub(crate) fn resume_offer(&self) -> Option<(String, Agent)> {
        let core = self.terminal.core.as_ref()?;
        if !self.terminal.live.connected || core.resume_offers().is_empty() {
            return None;
        }
        let pane = self.terminal.live.snapshot.as_ref()?;
        let pane = pane.focused_pane_id.clone()?;
        let agent = core.resume_offers().get(&pane)?;
        Some((pane, agent))
    }

    /// Says once per pane that it has an offer.
    pub(crate) fn poll_resume_offer(&mut self, cx: &mut Context<Self>) {
        let Some((pane, agent)) = self.resume_offer() else {
            return;
        };
        let state = self.shell.resume_offer.of(self.terminal.link.generation);
        if state.announced.insert(pane) {
            self.notifications.set_status(announcement(agent));
            cx.notify();
        }
    }

    /// The offer the menu draws now. A tap accepts this pane's and no other's.
    pub(crate) fn resume_row(&mut self) -> Option<Agent> {
        let offer = self.resume_offer();
        let state = self.shell.resume_offer.of(self.terminal.link.generation);
        let (pane, agent) = offer.unzip();
        state.row = pane;
        agent
    }

    /// The menu's row: types the agent's command into the pane it was
    /// offered for, then Return. The offer is spent only when the terminal
    /// takes typing now, so a refused tap can be repeated.
    pub(crate) fn accept_resume_offer(&mut self) {
        let Some((pane, _)) = self.resume_offer() else {
            return;
        };
        self.handoff.resume_typing();
        self.refresh_terminal_input();
        let generation = self.terminal.link.generation;
        let state = self.shell.resume_offer.of(generation);
        if state.row.as_ref() != Some(&pane) {
            // The focus moved after the row was drawn.
            self.terminal.live.status = "Not resumed: another pane has the focus".into();
            return;
        }
        if state.lines.contains(&pane) || self.handoff.preparing {
            self.terminal.live.status = "Not resumed: clear the terminal's line first".into();
            return;
        }
        let input = &self.terminal.input;
        let here = input.destination.as_ref().is_some_and(
            |destination| matches!(&destination.target, InputTarget::Pane(id) if *id == pane),
        );
        if !here
            || !input.ready
            || !input.composition.text.is_empty()
            || input.requires_gesture()
            || input.held_until_tap().is_some()
            || input.holds_size()
        {
            self.terminal.live.status = "Not resumed: tap the terminal first".into();
            return;
        }
        let core = self.terminal.core.as_ref();
        if let Some(folder) = core.and_then(|core| core.resume_offers().away(&pane)) {
            // The command continues the last conversation of the shell's folder.
            self.terminal.live.status = format!(
                "Not resumed: go to its folder first · {}",
                one_line(&folder)
            );
            return;
        }
        let Some(agent) = core.and_then(|core| core.resume_offers().take(&pane)) else {
            return;
        };
        if let Some(command) = self.terminal.input.commit(agent.command()) {
            self.send_terminal(command);
        }
        let enter = KeyDownEvent {
            keystroke: Keystroke {
                key: "enter".into(),
                modifiers: Modifiers::none(),
                key_char: None,
            },
            is_held: false,
            prefer_character_input: false,
        };
        let report_all = self.terminal.input.report_all;
        if let Some(press) = self.terminal.input.key_down(&enter, report_all) {
            self.send_terminal(press);
            if let Some(release) = self.terminal.input.key_up("enter") {
                self.send_terminal(release);
            }
        }
    }
}

#[cfg(test)]
#[path = "resume_offer_tests.rs"]
mod tests;
