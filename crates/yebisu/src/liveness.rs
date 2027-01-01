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
    /// The view's link when asked. Unique in the process, so the view is
    /// found by it wherever a host switch moved it meanwhile (review N4),
    /// and one dialed or left since is not dialed again.
    generation: u64,
    probe: Probe,
    /// The bytes it had received at the last read, and for how long no more
    /// have come.
    heard: u64,
    silent: Duration,
}

impl Asked {
    /// One [`TICK`] later: whether the link has been silent too long.
    fn expired(&mut self) -> bool {
        let heard = self.probe.heard();
        self.silent = if heard == self.heard {
            self.silent + TICK
        } else {
            Duration::ZERO
        };
        self.heard = heard;
        self.silent >= DEADLINE
    }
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
/// a version mismatch waits for Reconnect. A link carried by ET is asked
/// with its session's own check (`et/registry.rs`, `Carried::check`).
fn ask(view: &mut TerminalView) -> Option<Asked> {
    if !view.reconnect.automatic || view.live.version_mismatch.get().is_some() {
        return None;
    }
    let Some(core) = &view.core else {
        view.link.check_liveness();
        return None;
    };
    let probe = match crate::et::registry::carried(view.link.generation) {
        Some(carried) => core.check_et_liveness(carried)?,
        None => core.check_liveness()?,
    };
    Some(Asked {
        generation: view.link.generation,
        heard: probe.heard(),
        probe,
        silent: Duration::ZERO,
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
        asked.extend(ask(&mut self.terminal));
        for view in self
            .board
            .hidden
            .values_mut()
            .chain(self.board.hidden_core.values_mut())
        {
            asked.extend(ask(view));
        }
        self.await_answers(asked, cx);
    }

    /// E3: the return after a Background that parked links on ET
    /// (`et/park.rs`) asks each of them; one whose session ended meanwhile
    /// is dialed again at once, over SSH.
    pub(crate) fn check_parked_links(&mut self, cx: &mut Context<Self>) {
        let mut asked = Vec::new();
        let mut ended = Vec::new();
        for view in std::iter::once(&mut self.terminal)
            .chain(self.board.hidden.values_mut())
            .chain(self.board.hidden_core.values_mut())
        {
            if !std::mem::take(&mut view.reconnect.parked) {
                continue;
            }
            match ask(view) {
                Some(link) => asked.push(link),
                None if view.core.as_ref().is_some_and(|core| core.finished()) => {
                    ended.push(view.link.generation);
                }
                None => {}
            }
        }
        for generation in ended {
            self.redial_unanswered(generation, cx);
        }
        if !asked.is_empty() {
            self.await_answers(asked, cx);
        }
    }

    /// Reads the answers of `asked` until each answered, failed or stayed
    /// silent for [`DEADLINE`]; replaces the reads of an earlier return.
    fn await_answers(&mut self, asked: Vec<Asked>, cx: &mut Context<Self>) {
        let liveness = &mut self.grace.liveness;
        liveness.round = liveness.round.wrapping_add(1);
        liveness.asked = asked;
        if liveness.asked.is_empty() {
            return;
        }
        let round = liveness.round;
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(TICK).await;
                let done = weak
                    .update(cx, |this, cx| this.read_answers(round, cx))
                    .unwrap_or(true);
                if done {
                    break;
                }
            }
        })
        .detach();
    }

    /// Dials again each asked link that failed, and each that has neither
    /// answered nor sent anything for [`DEADLINE`]. Whether nothing is left to read.
    fn read_answers(&mut self, round: u64, cx: &mut Context<Self>) -> bool {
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
                    unanswered.push(asked.generation);
                    false
                }
                None if asked.expired() => {
                    unanswered.push(asked.generation);
                    false
                }
                None => true,
            });
        for generation in unanswered {
            self.redial_unanswered(generation, cx);
        }
        self.grace.liveness.asked.is_empty()
    }

    /// The same dial as `core_redial` makes for a link that ended, for the
    /// view whose link is still `generation`. A link carried by ET is
    /// abandoned first: its session is killed, its queued input cancelled,
    /// and its host's dial is SSH (E3).
    fn redial_unanswered(&mut self, generation: u64, cx: &mut Context<Self>) {
        if mutated(Mutant::EtLossKept) && crate::et::registry::carried(generation).is_some() {
            return;
        }
        let lost_et = crate::et::registry::abandon(generation);
        if self.terminal.link.current(generation) {
            if self.terminal.open && self.terminal.core.is_some() {
                if lost_et && let Some(core) = &self.terminal.core {
                    core.invalidate_input();
                }
                crate::diagnostics::record("grace_redial_unanswered");
                // The frame stays on screen while the dial runs.
                self.terminal.retain_frame(self.board.selection);
                self.connect_core(cx);
            }
            return;
        }
        let Some((host, view)) = self
            .board
            .hidden_core
            .iter_mut()
            .find(|(_, view)| view.link.current(generation))
        else {
            return;
        };
        let host = host.clone();
        let name = if mutated(Mutant::SilentSessionKept) {
            view.core.as_ref().map(|core| core.name().to_owned())
        } else {
            // The silent session goes first, as at a Background: a view
            // auto-connect opened is dialed again only while it waits
            // (`open_auto_connected`), and `core_redial` keeps asking for
            // the space when its server cannot be asked (review B1).
            view.core.take().map(|core| {
                if lost_et {
                    core.invalidate_input();
                }
                let name = core.name().to_owned();
                view.reconnect.core_session_on_return = Some(name.clone());
                view.live.connected = false;
                name
            })
        };
        let Some(name) = name else {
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
