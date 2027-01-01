//! The recordings of every saved host on this iPad: fetched over SSH, sealed on
//! its disk, played and searched without a connection. The contract is
//! docs/night-replay.md; the screens are in `shell/night`.
//!
//! The UI thread owns a [`Recordings`]. Every call on it returns at once: it
//! leaves a wish for a worker or takes the latest `Arc` out of a mailbox. Files,
//! the network and the Keychain are touched on threads named `yebisu-rec-…` only.
mod forgotten;
mod hooks;
mod keeper;
pub(crate) mod news;
pub(crate) mod pages;
pub(crate) mod play;
mod received;
pub(crate) mod search;
pub(crate) mod shared;
pub(crate) mod state;
pub(crate) mod store;
pub(crate) mod sync;

pub(crate) use news::News;
pub(crate) use pages::Pages;
pub(crate) use play::Player;
pub(crate) use search::{Found, Scope};
pub(crate) use shared::Shared;
pub(crate) use state::{Host, Night, Run, State};

use shared::Parts;
use std::sync::Arc;
use yebisu_recall::{
    model::{Moment, TerminalUid},
    sync::Action,
};

/// Dropping it ends every worker.
#[derive(Debug)]
pub(crate) struct Recordings {
    shared: Arc<Shared>,
    /// What the app's lifecycle allows now (`hooks`).
    run: Run,
    /// The terminal picture drawn last, to see that a terminal is in use.
    drawn: Option<usize>,
}

/// Recordings that never are any: what tests of the rest of the app have.
impl Default for Recordings {
    fn default() -> Self {
        Self::over(Arc::new(Shared::new(None)))
    }
}

impl Drop for Recordings {
    fn drop(&mut self) {
        self.shared.change(|plan| plan.closed = true);
        self.shared.hunt.wake();
    }
}

impl Recordings {
    /// The app's: in its container, over its SSH, with the Keychain's key.
    #[cfg(target_os = "ios")]
    pub(crate) fn new() -> Self {
        let Some(state) = sheprd_client::local_path::state_dir() else {
            return Self::default();
        };
        Self::with(Parts {
            root: state.join("recordings"),
            vault: Arc::new(store::vault::Keychain),
            disk: Arc::new(store::disk::System),
            connector: Arc::new(sync::link::Ssh),
            limit: store::LIMIT,
            reserve: store::RESERVE,
            patience: shared::PATIENCE,
            relist: shared::RELIST,
        })
    }

    /// Off the iPad there is nothing to record on.
    #[cfg(not(target_os = "ios"))]
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn with(parts: Parts) -> Self {
        let shared = Arc::new(Shared::new(Some(parts)));
        let started = keeper::start(&shared).and_then(|()| sync::start(&shared));
        if let Err(error) = started {
            tracing::warn!(kind = ?error.kind(), "recordings workers did not start");
        }
        Self::over(shared)
    }

    fn over(shared: Arc<Shared>) -> Self {
        Self {
            shared,
            // The app starts in front.
            run: Run::On,
            drawn: None,
        }
    }

    /// Follows the saved hosts, the selected one and the app's lifecycle; from
    /// the 33 ms poll.
    pub(crate) fn reconcile(&mut self, hosts: &[Host], selected: Option<&str>, run: Run) {
        let changed = self.shared.plan(|plan| {
            let changed = plan.reconcile(hosts, selected, run);
            plan.news |= changed;
            changed
        });
        if changed {
            self.shared.change(|_| ());
        }
    }

    /// Somebody types into a terminal or its program prints: fetching without
    /// being asked for slows down for a moment.
    pub(crate) fn note_use(&self) {
        self.shared.plan(sync::plan::Plan::note_use);
    }

    /// The app returned after the system may have cut its connections: every
    /// line is made anew.
    pub(crate) fn redial(&self) {
        self.shared.change(|plan| plan.epoch += 1);
    }

    /// No line to a host is open: the app may be suspended.
    pub(crate) fn is_resting(&self) -> bool {
        self.shared.is_resting()
    }

    /// [`Self::is_resting`], for another thread.
    pub(crate) fn resting(&self) -> impl Fn() -> bool + Send + use<> {
        let shared = Arc::clone(&self.shared);
        move || shared.is_resting()
    }

    /// Wakes one listener when any mailbox here has something new.
    pub(crate) fn news(&self) -> Arc<News> {
        Arc::clone(&self.shared.news)
    }

    pub(crate) fn state(&self) -> Arc<State> {
        self.shared.state()
    }

    /// Asks every host for its report of a period. Until they answer,
    /// [`Self::report`] gives what was received before.
    pub(crate) fn request_report(&self, from: Moment, to: Moment) {
        self.shared.change(|plan| {
            plan.want_report(from, to);
        });
    }

    /// The latest report, read from the disk when no host has answered since the
    /// app started.
    pub(crate) fn report(&self) -> Option<Arc<Night>> {
        self.shared.night()
    }

    /// Searches the text on this iPad. A newer query ends the older one, and an
    /// empty one only does that.
    pub(crate) fn search(&self, query: &str, generation: u64) {
        self.search_in(query, Scope::default(), generation);
    }

    /// [`Self::search`] within one host or a time.
    pub(crate) fn search_in(&self, query: &str, scope: Scope, generation: u64) {
        search::hunt::Hunt::search(&self.shared, query, scope, generation);
    }

    /// The queries remembered, the newest first; empty until the store is open.
    pub(crate) fn recent(&self) -> Arc<[String]> {
        self.shared.recent()
    }

    /// Remembers a query the owner used. It is sealed like the recordings: what
    /// was searched can be as private as what was found.
    pub(crate) fn remember(&self, query: &str) {
        self.shared.remember(query);
    }

    /// The latest answer; compare its generation.
    pub(crate) fn found(&self) -> Option<Arc<Found>> {
        shared::lock(&self.shared.found).clone()
    }

    /// Opens a recording, and fetches what of it is not here.
    pub(crate) fn player(&self, uid: TerminalUid) -> Player {
        Player::open(&self.shared, uid)
    }

    /// Opens a recording as text.
    pub(crate) fn pages(&self, uid: TerminalUid) -> Pages {
        Pages::open(&self.shared, uid)
    }

    /// Asks a host to pause, resume or forget a terminal; the answer is in
    /// [`State`]. Forgetting deletes the copy here once the host confirms.
    pub(crate) fn control(&self, target: &str, uid: TerminalUid, action: Action) {
        self.shared.change(|plan| {
            plan.wish(target, uid, action);
            plan.news = true;
        });
    }

    /// Tries a host again now that is waiting or had no recorder.
    pub(crate) fn retry(&self, target: &str) {
        self.shared.change(|plan| plan.retry(target));
    }

    /// Deletes every copy, after the Keychain lost their key (`Shelf::KeyLost`)
    /// or when the owner wants the space. They are fetched again.
    pub(crate) fn start_over(&self) {
        self.shared.change(|plan| {
            plan.wipe = true;
            plan.ready = false;
            plan.epoch += 1;
        });
    }
}

#[cfg(test)]
mod real_tests;
#[cfg(test)]
pub(crate) mod test_support;
