//! The … menu's row for an agent that ended with its host: it types the
//! command that resumes it into the shell that came back, and leaves Return
//! to the person (`core/status/resume.rs`).
use crate::{
    Error, Result,
    app::Smoke,
    core::Command,
    terminal::InputTarget,
    terminal_input::{Destination, destination},
};
use sheprd_client::protocol::ClientPaneInputEvent;

pub(crate) const LABEL: &str = "Type resume command";

impl Smoke {
    /// The focused pane, and what the row would type there; `None` hides it.
    pub(crate) fn resume_line(&self) -> Option<(Destination, String)> {
        let terminal = &self.terminal;
        let core = terminal.core.as_ref().filter(|_| terminal.core_mode)?;
        let at = destination(&terminal.live, terminal.link.generation)?;
        let InputTarget::Pane(address) = &at.target else {
            return None;
        };
        let line = core.lost_agent(address)?.resume()?;
        Some((at, line))
    }

    pub(crate) fn type_resume_line(&mut self) -> Result<()> {
        let gone = || Error::Ssh("The shell is busy now".into());
        let (at, line) = self.resume_line().ok_or_else(gone)?;
        let core = self.terminal.core.as_ref().ok_or_else(gone)?;
        core.send(Command::Input(at, ClientPaneInputEvent::Paste(line)))
    }
}

#[cfg(test)]
#[path = "../herdr2_frame_tests/resume.rs"]
mod tests;
