//! A return to links the Background grace held (`background_grace.rs`):
//! each link is asked whether it lives, and only one that does not answer
//! is dialed again, so a return to live links waits for nothing (owner:
//! no wait of seconds on a return). A late return, or one after the system
//! cut the grace short, also opens the port forwards again (review 15).
//!
//! Herdr 1: the fork pings the link and ends it when no answer comes within
//! its liveness timeout (`Link::check_liveness`); `core_redial` dials it
//! again as any link that ended on its own. Herdr 2: `Core::is_lost` only
//! reads what the connection saw, and a link that went silent while the app
//! was suspended has seen nothing yet; a request with [`DEADLINE`] decides
//! (`core/liveness.rs`, review 13).
use crate::{
    app::Smoke,
    core::liveness::{DEADLINE, Probe},
    hosts::mutants::{Mutant, mutated},
    terminal_view::TerminalView,
};
use gpui::Context;
use std::time::Duration;

/// How often the answers are read while they come in.
const TICK: Duration = Duration::from_millis(50);

/// A Herdr 2 view whose link was asked.
struct Asked {
    /// The hidden view's host; `None` for the selected view.
    hidden: Option<String>,
    /// The view's link when asked: one dialed or left since is not dialed
    /// again.
    generation: u64,
    probe: Probe,
}

/// The requests of the latest return.
#[derive(Default)]
pub(crate) struct Liveness {
    asked: Vec<Asked>,
    /// Counts returns, so the reads of an earlier one stop.
    round: u64,
}

impl Liveness {
    /// Whether every asked link has answered or failed.
    #[cfg(all(test, not(target_os = "ios")))]
    pub(crate) fn answered(&self) -> bool {
        self.asked
            .iter()
            .all(|asked| asked.probe.answer().is_some())
    }

    /// Links asked and not read yet.
    #[cfg(all(test, not(target_os = "ios")))]
    pub(crate) fn waiting(&self) -> usize {
        self.asked.len()
    }
}

/// Asks `view`'s link, unless it is not redialed anyway: a manual view or
/// a version mismatch waits for Reconnect.
fn ask(view: &mut TerminalView, hidden: Option<String>) -> Option<Asked> {
    if !view.reconnect.automatic || view.live.version_mismatch.get().is_some() {
        return None;
    }
    let Some(core) = &view.core else {
        view.link.check_liveness();
        return None;
    };
    Some(Asked {
        hidden,
        generation: view.link.generation,
        probe: core.check_liveness()?,
    })
}

impl Smoke {
    /// An Active found the links held; `reopen` when the system may have
    /// suspended the app meanwhile: more than the grace passed, or the app
    /// stopped running within it (`Return::reopens_forwards`).
    pub(crate) fn check_held_links(&mut self, reopen: bool, cx: &mut Context<Self>) {
        if reopen && !mutated(Mutant::LateKeepsForwards) {
            self.forwards.reopen();
        }
        let mut asked = Vec::new();
        asked.extend(ask(&mut self.terminal, None));
        for (host, view) in self
            .board
            .hidden
            .iter_mut()
            .chain(self.board.hidden_core.iter_mut())
        {
            asked.extend(ask(view, Some(host.clone())));
        }
        let liveness = &mut self.grace.liveness;
        liveness.round = liveness.round.wrapping_add(1);
        liveness.asked = asked;
        if liveness.asked.is_empty() {
            return;
        }
        let round = liveness.round;
        cx.spawn(async move |weak, cx| {
            let mut waited = Duration::ZERO;
            loop {
                cx.background_executor().timer(TICK).await;
                waited += TICK;
                let expired = waited >= DEADLINE;
                let done = weak
                    .update(cx, |this, cx| this.read_answers(round, expired, cx))
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    /// Dials again each asked link that failed, and once `expired` each
    /// that has not answered. Whether nothing is left to read.
    fn read_answers(&mut self, round: u64, expired: bool, cx: &mut Context<Self>) -> bool {
        if self.grace.liveness.round != round {
            return true;
        }
        let mut unanswered = Vec::new();
        self.grace
            .liveness
            .asked
            .retain_mut(|asked| match asked.probe.answer() {
                Some(true) => false,
                Some(false) => {
                    unanswered.push((asked.hidden.take(), asked.generation));
                    false
                }
                None if expired => {
                    unanswered.push((asked.hidden.take(), asked.generation));
                    false
                }
                None => true,
            });
        for (hidden, generation) in unanswered {
            self.redial_unanswered(hidden, generation, cx);
        }
        self.grace.liveness.asked.is_empty()
    }

    /// The same dial as `core_redial` makes for a link that ended.
    fn redial_unanswered(
        &mut self,
        hidden: Option<String>,
        generation: u64,
        cx: &mut Context<Self>,
    ) {
        let Some(host) = hidden else {
            if self.terminal.open && self.terminal.link.current(generation) {
                crate::diagnostics::record("grace_redial_unanswered");
                // The frame stays on screen while the dial runs.
                self.terminal.retain_frame(self.board.selection);
                self.connect_core(cx);
            }
            return;
        };
        let Some(name) = self
            .board
            .hidden_core
            .get(&host)
            .filter(|view| view.link.current(generation))
            .and_then(|view| view.core.as_ref())
            .map(|core| core.name().to_owned())
        else {
            return;
        };
        crate::diagnostics::record("grace_redial_unanswered");
        self.redial_hidden_core(host, name, cx);
    }
}

// mutants::with is a host-test seam (hosts/mutants.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "liveness_tests.rs"]
mod tests;
