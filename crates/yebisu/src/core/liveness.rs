//! One request to a Herdr 2 link, for the return to links the Background
//! grace held (`liveness.rs`, `grace.rs`). `Core::is_lost` only reads a flag
//! the connection's worker sets once it has seen the link fail; a link that
//! went silent while the app was suspended has not failed yet, so the return
//! asks it something and waits at most [`DEADLINE`] (adversarial review 13)
//! without a byte of it: an answer behind a large frame is on its way.
pub(crate) mod arrived;

use super::Session;
use crate::hosts::mutants::{Mutant, mutated};
use sheprd_core_client::CoreBackend;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

/// How long a held link that has not answered may stay silent before it is
/// dialed again.
pub(crate) const DEADLINE: Duration = Duration::from_secs(3);

/// The connection a session's worker dialed, once it has.
pub(crate) type Connection = Arc<OnceLock<CoreBackend>>;

/// One request in flight. The thread that waits for it ends with the
/// request: at the core's own call timeout at the latest.
pub(crate) struct Probe {
    answer: Arc<OnceLock<bool>>,
    /// What the link receives meanwhile; `None` on ET, whose own check
    /// decides.
    arrived: Option<arrived::Arrived>,
}

impl Probe {
    /// `Some(true)` once the core answered, `Some(false)` once the request
    /// failed, `None` while it waits.
    pub(crate) fn answer(&self) -> Option<bool> {
        self.answer.get().copied()
    }

    /// The bytes the link has received so far.
    pub(crate) fn heard(&self) -> u64 {
        self.arrived.as_ref().map_or(0, arrived::Arrived::bytes)
    }
}

/// Asks until the core answers. One request may run out of the client's time
/// behind what the link is still receiving; it is asked again unless the
/// link was silent all that time or is lost.
fn answered(
    mut ask: impl FnMut() -> bool,
    lost: impl Fn() -> bool,
    heard: impl Fn() -> u64,
) -> bool {
    loop {
        let before = heard();
        if ask() {
            return true;
        }
        if lost() || heard() == before {
            return false;
        }
    }
}

impl Session {
    /// Asks the core for its terminals on a thread of its own. `None` while
    /// the worker still dials and once it has stopped: those links follow
    /// their own paths (a dial, `core_redial`).
    pub(crate) fn check_liveness(&self) -> Option<Probe> {
        if self.finished() {
            return None;
        }
        let backend = self.connection.get()?.clone();
        let answer = Arc::new(OnceLock::new());
        if mutated(Mutant::LivenessReadsFlag) {
            let _ = answer.set(!backend.core().is_lost());
            return Some(Probe {
                answer,
                arrived: None,
            });
        }
        let arrived = arrived::of(&backend);
        let counted = arrived.clone();
        let written = Arc::clone(&answer);
        let spawned = std::thread::Builder::new()
            .name("yebisu-core-liveness".into())
            .spawn(move || {
                let core = backend.core();
                let _ = written.set(answered(
                    || core.list(false).is_ok(),
                    || core.is_lost(),
                    || counted.as_ref().map_or(0, arrived::Arrived::bytes),
                ));
            });
        if spawned.is_err() {
            let _ = answer.set(false);
        }
        Some(Probe { answer, arrived })
    }

    /// `check_liveness` for a link carried by ET: the session's own check
    /// (`et/registry.rs`, `Carried::check`), which kills a revoked session,
    /// on a thread of its own. `None` once the worker has stopped.
    pub(crate) fn check_et_liveness(&self, carried: crate::et::registry::Carried) -> Option<Probe> {
        if self.finished() {
            return None;
        }
        let answer = Arc::new(OnceLock::new());
        let written = Arc::clone(&answer);
        let spawned = std::thread::Builder::new()
            .name("yebisu-et-liveness".into())
            .spawn(move || {
                let _ = written.set(carried.check());
            });
        if spawned.is_err() {
            let _ = answer.set(false);
        }
        Some(Probe {
            answer,
            arrived: None,
        })
    }
}

#[cfg(test)]
#[path = "liveness_tests.rs"]
mod tests;
