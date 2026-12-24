//! The agents' keys in the command catalog: the next agent that waits, the
//! one before it, back to the agent shown before, and the answers of the pad.
//!
//! The catalog (`actions.rs`) holds these commands only in a design with
//! `agent_keys`. Their keys are the app's own: the shared table has none for
//! agents. ⌥⌘ and a digit answers from anywhere in the window, and it takes
//! the pad's way, so a question that has changed gets nothing.
use crate::{
    actions::availability::UnavailableReason,
    app::Smoke,
    shell::{answer_pad::PadKey, sidebar::AgentIdentity},
};
use gpui::{Context, Window};
use sheprd_commands::Command;

/// Which of the commands can run in the frame drawn last.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct AgentKeys {
    waiting: bool,
    back: bool,
    /// Bit `n`: the pad shows answer `n`.
    answers: u16,
}

pub(crate) const fn is_agent_command(command: Command) -> bool {
    matches!(
        command,
        Command::NextAgent
            | Command::PreviousAgent
            | Command::Back
            | Command::AgentNumber(1..=9)
    )
}

/// The app's own keys for them, on every platform.
pub(crate) const fn shortcuts(command: Command) -> Option<&'static [&'static str]> {
    Some(match command {
        Command::NextAgent => &["cmd-j"],
        Command::PreviousAgent => &["cmd-shift-j"],
        Command::Back => &["cmd-["],
        Command::AgentNumber(1) => &["cmd-alt-1"],
        Command::AgentNumber(2) => &["cmd-alt-2"],
        Command::AgentNumber(3) => &["cmd-alt-3"],
        Command::AgentNumber(4) => &["cmd-alt-4"],
        Command::AgentNumber(5) => &["cmd-alt-5"],
        Command::AgentNumber(6) => &["cmd-alt-6"],
        Command::AgentNumber(7) => &["cmd-alt-7"],
        Command::AgentNumber(8) => &["cmd-alt-8"],
        Command::AgentNumber(9) => &["cmd-alt-9"],
        _ => return None,
    })
}

impl AgentKeys {
    /// Whether the pad shows answer `number`.
    pub(crate) fn answers(self, number: u8) -> bool {
        self.answers & (1 << (number & 15)) != 0
    }

    /// Why `command` cannot run now; `None` when it can, or is no agent's.
    pub(crate) fn unavailable(self, command: Command) -> Option<UnavailableReason> {
        match command {
            Command::NextAgent | Command::PreviousAgent if !self.waiting => {
                Some(UnavailableReason::Agent("No other agent waits"))
            }
            Command::Back if !self.back => {
                Some(UnavailableReason::Agent("No agent was shown before"))
            }
            Command::AgentNumber(number) if !self.answers(number) => {
                Some(UnavailableReason::Agent("No such answer on the screen"))
            }
            _ => None,
        }
    }
}

impl Smoke {
    pub(super) fn agent_keys(&mut self) -> AgentKeys {
        if !crate::shell::design::current().agent_keys {
            return AgentKeys::default();
        }
        let live = self.live_agents();
        let state = &self.shell.advance;
        let answers = self.shell.pad.shown().map_or(0, |shown| {
            let keys = shown.question.choices.iter();
            keys.filter_map(|choice| choice.key.parse::<u16>().ok())
                .fold(0, |bits, number| bits | (1 << (number & 15)))
        });
        AgentKeys {
            waiting: !state.others.is_empty(),
            back: state.history.last(|id| live.contains(id)).is_some(),
            answers,
        }
    }

    /// The agent `steps` (1 or -1) after the shown one among those that
    /// wait, longest first; from an agent that does not wait, the first
    /// (last) of them.
    pub(super) fn waiting_beside(&self, forward: bool) -> Option<AgentIdentity> {
        let state = &self.shell.advance;
        let ids = || state.others.iter().map(|to| &to.line.row.identity);
        let shown = state.line.as_ref().map(|line| &line.row.identity);
        let position = |id: &AgentIdentity| state.waiting.iter().position(|other| other == id);
        let at = shown.filter(|_| state.waits).and_then(position);
        let found = match (at, forward) {
            (Some(at), true) => ids().find(|id| position(id) > Some(at)).or(ids().next()),
            (Some(at), false) => {
                let before = ids().filter(|id| position(id) < Some(at)).last();
                before.or(ids().last())
            }
            (None, true) => ids().next(),
            (None, false) => ids().last(),
        };
        found.cloned()
    }

    /// Runs one of the agents' commands; `None` for any other command.
    pub(crate) fn run_agent_command(
        &mut self,
        command: Command,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<crate::Result<()>> {
        if !is_agent_command(command) {
            return None;
        }
        if self.input_modal() || self.new_space_open() {
            return Some(Err(crate::Error::Answer("Close the sheet first")));
        }
        self.actions.key_status = None;
        if let Some(reason) = self.actions.agents.unavailable(command) {
            return Some(Err(crate::Error::Ssh(reason.to_string())));
        }
        match command {
            Command::NextAgent | Command::PreviousAgent => {
                if let Some(id) = self.waiting_beside(command == Command::NextAgent) {
                    self.go_to(&id, window, cx);
                }
            }
            Command::Back => {
                self.go_back(window, cx);
            }
            Command::AgentNumber(number) => {
                // The palette holds the terminal's input until it is closed.
                self.close_palette(window, cx);
                let key = number.to_string();
                if let Some(shown) = self.shell.pad.shown().cloned() {
                    let name = format!("pad-answer-{key}");
                    return Some(self.press_pad(&shown, &name, &PadKey::Type(key), cx));
                }
            }
            _ => return None,
        }
        Some(Ok(()))
    }
}
