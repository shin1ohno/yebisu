//! Resume an agent that a host restart ended (issue 288, `core/resume.rs`).
//!
//! The offer is the first row of the … menu while the focused pane has one,
//! and one line in the status bar says so once per pane. Nothing is typed
//! until the row is tapped.
use crate::{app::Smoke, core::resume::Agent, terminal::InputTarget};
use gpui::{Context, KeyDownEvent, Keystroke, Modifiers};
use std::collections::BTreeSet;

/// The panes of one connection whose offer the status bar has announced.
#[derive(Debug, Default)]
pub(crate) struct ResumeOfferState {
    generation: u64,
    announced: BTreeSet<String>,
}

fn announcement(agent: Agent) -> String {
    let name = agent.name();
    format!("{name} ended when the host restarted · Resume is in the … menu")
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
        let state = &mut self.shell.resume_offer;
        let generation = self.terminal.link.generation;
        if state.generation != generation {
            *state = ResumeOfferState {
                generation,
                ..Default::default()
            };
        }
        if state.announced.insert(pane) {
            self.notifications.set_status(announcement(agent));
            cx.notify();
        }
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
        let input = &self.terminal.input;
        let here = input.destination.as_ref().is_some_and(
            |destination| matches!(&destination.target, InputTarget::Pane(id) if *id == pane),
        );
        if !here || !input.ready || !input.composition.text.is_empty() || input.requires_gesture() {
            self.terminal.live.status = "Not resumed: tap the terminal first".into();
            return;
        }
        let agent = self.terminal.core.as_ref();
        let Some(agent) = agent.and_then(|core| core.resume_offers().take(&pane)) else {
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
