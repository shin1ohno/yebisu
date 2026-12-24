//! One request to a Herdr 2 link, for the return to links the Background
//! grace held (`liveness.rs`, `grace.rs`). `Core::is_lost` only reads a flag
//! the connection's worker sets once it has seen the link fail; a link that
//! went silent while the app was suspended has not failed yet, so the return
//! asks it something and waits at most [`DEADLINE`] (adversarial review 13).
use super::Session;
use crate::hosts::mutants::{Mutant, mutated};
use sheprd_core_client::CoreBackend;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};

/// How long a held link has to answer before it is dialed again.
pub(crate) const DEADLINE: Duration = Duration::from_secs(3);

/// The connection a session's worker dialed, once it has.
pub(crate) type Connection = Arc<OnceLock<CoreBackend>>;

/// One request in flight. The thread that waits for it ends with the
/// request: at the core's own call timeout at the latest.
pub(crate) struct Probe {
    answer: Arc<OnceLock<bool>>,
}

impl Probe {
    /// `Some(true)` once the core answered, `Some(false)` once the request
    /// failed, `None` while it waits.
    pub(crate) fn answer(&self) -> Option<bool> {
        self.answer.get().copied()
    }
}

impl Session {
    /// The worker's connection while it runs: the answer deck reads this
    /// core's questions over it instead of dialing the host again. The
    /// worker's disconnect ends it for every holder.
    pub(crate) fn backend(&self) -> Option<CoreBackend> {
        if self.finished() {
            return None;
        }
        self.connection.get().cloned()
    }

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
            return Some(Probe { answer });
        }
        let written = Arc::clone(&answer);
        let spawned = std::thread::Builder::new()
            .name("yebisu-core-liveness".into())
            .spawn(move || {
                let _ = written.set(backend.core().list(false).is_ok());
            });
        if spawned.is_err() {
            let _ = answer.set(false);
        }
        Some(Probe { answer })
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
        Some(Probe { answer })
    }
}
