//! What the person asked for while the reader had the connection's state. The
//! reader thread locks it to apply a publication (`link.rs`), and the UI
//! thread never waits for that: the act is kept, and runs again with the next
//! frame until the state is free (#160).
use crate::{
    app::Smoke,
    input_target::{Until, place},
    live::Live,
};
use gpui::{Context, Window};
use std::{
    collections::VecDeque,
    sync::{Mutex, MutexGuard, TryLockError},
    time::{Duration, Instant},
};

/// How long an act waits. The reader has the state for milliseconds: one that
/// takes longer hangs, or the app was away and drew no frames. Nobody means
/// the act any more then, and what was typed behind it must not wait for ever.
const LIMIT: Duration = Duration::from_secs(5);

/// What an act is to what the person types or asks for behind it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    /// It leads to another terminal, and what is typed next is for that one.
    Moves,
    /// A request as well, and a connection has one at a time; the cursor
    /// stays where it is.
    Stays,
    Rename,
    /// It opens the search, and what is typed next is the query.
    Find,
}

/// Where an act was aimed. It runs only while the host, its connection and
/// the selection are unchanged, so never where nobody asked for it.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Aim {
    host: String,
    generation: u64,
    selection: u64,
}

type Run = dyn FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> crate::Result<()>;

struct Act {
    kind: Kind,
    aim: Aim,
    /// What the person types behind it waits for this switch.
    switch: Option<u64>,
    since: Instant,
    run: Box<Run>,
}

/// The acts that wait for the reader, oldest first.
#[derive(Default)]
pub(crate) struct Kept {
    acts: VecDeque<Act>,
    /// Since when the one that runs now has waited, until it is kept again.
    running: Option<Instant>,
    /// The reader had the state in this frame already.
    tried: bool,
}

impl Kept {
    pub(crate) fn waits(&self) -> bool {
        !self.acts.is_empty()
    }
    pub(crate) fn has_find(&self) -> bool {
        self.acts.iter().any(|act| act.kind == Kind::Find)
    }
    /// The person took the search back, or asks for it anew.
    pub(crate) fn drop_find(&mut self) -> bool {
        let waited = self.has_find();
        self.acts.retain(|act| act.kind != Kind::Find);
        waited
    }
}

impl Smoke {
    fn aim(&self) -> Aim {
        Aim {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
            selection: self.board.selection,
        }
    }

    /// Whether a request for the terminal shown waits, as
    /// `TerminalView::navigating` has one that was sent.
    pub(crate) fn request_waits(&self) -> bool {
        let aim = self.aim();
        let request = |act: &Act| matches!(act.kind, Kind::Moves | Kind::Stays);
        let mut acts = self.kept.acts.iter();
        acts.any(|act| act.aim == aim && request(act))
    }

    /// The state in `inbox` for an act of the person. `None`: the reader has
    /// it, or earlier acts wait for it, and this one is to be kept.
    pub(crate) fn free_state<'a>(
        &self,
        inbox: &'a Mutex<Live>,
    ) -> crate::Result<Option<MutexGuard<'a, Live>>> {
        if self.kept.waits() && self.kept.running.is_none() {
            return Ok(None);
        }
        match inbox.try_lock() {
            Ok(live) => Ok(Some(live)),
            Err(TryLockError::WouldBlock) => Ok(None),
            Err(TryLockError::Poisoned(_)) => {
                Err(crate::Error::Ssh("Host state unavailable".into()))
            }
        }
    }

    /// Keeps an act that found no free state. One request at a time, as when
    /// the first was sent already.
    pub(crate) fn keep(
        &mut self,
        kind: Kind,
        run: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) -> crate::Result<()> + 'static,
    ) -> crate::Result<()> {
        if matches!(kind, Kind::Moves | Kind::Stays) && self.request_waits() {
            return Err(crate::Error::Ssh(
                "Host unavailable or navigation pending".into(),
            ));
        }
        let now = Instant::now();
        let again = self.kept.running.take();
        let act = Act {
            kind,
            aim: self.aim(),
            switch: (kind == Kind::Moves).then(|| self.terminal.switch.ask(Until::Sent, now)),
            since: again.unwrap_or(now),
            run: Box::new(run),
        };
        if again.is_some() {
            self.kept.acts.push_front(act);
        } else {
            self.kept.acts.push_back(act);
        }
        Ok(())
    }

    /// Called from every draw: runs what waits once the current effects
    /// settle, outside of `render`.
    pub(crate) fn schedule_kept_acts(&self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        if self.input_port.no_frame {
            return;
        }
        if self.kept.waits() && !self.kept.tried {
            cx.defer_in(window, Self::run_kept_acts);
        }
    }

    /// Every poll, as no frame may come: ends what waited too long, or whose
    /// aim is gone, and asks for the frame that runs the rest.
    pub(crate) fn expire_kept_acts(&mut self, now: Instant, cx: &mut Context<Self>) {
        self.kept.tried = false;
        for act in std::mem::take(&mut self.kept.acts) {
            match self.over(&act, now) {
                Some(why) => self.end_act(&act, Err(why)),
                None => self.kept.acts.push_back(act),
            }
            cx.notify();
        }
    }

    /// Why `act` is not to run any more.
    fn over(&self, act: &Act, now: Instant) -> Option<crate::Error> {
        let why = if act.aim != self.aim() {
            "Focus changed; try again"
        } else if now.saturating_duration_since(act.since) >= LIMIT {
            "Host state busy; try again"
        } else {
            return None;
        };
        Some(crate::Error::Ssh(why.into()))
    }

    fn run_kept_acts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        while let Some(mut act) = self.kept.acts.pop_front() {
            let result = match self.over(&act, Instant::now()) {
                Some(why) => Err(why),
                None => {
                    // An act clears what the key before it was told. The
                    // person has not pressed this one again.
                    let told = self.actions.key_status.take();
                    self.kept.running = Some(act.since);
                    let run = std::mem::replace(&mut act.run, Box::new(|_, _, _| Ok(())));
                    let result = run(self, window, cx);
                    self.actions.key_status = self.actions.key_status.take().or(told);
                    if self.kept.running.take().is_none() {
                        // The reader has the state still: with the next frame,
                        // and not before, whatever draws again in this one.
                        self.kept.tried = true;
                        cx.on_next_frame(window, |this, _, cx| {
                            this.kept.tried = false;
                            cx.notify();
                        });
                        return;
                    }
                    result
                }
            };
            self.end_act(&act, result);
        }
        cx.notify(); // the next frame tells the core
    }

    /// A request that was sent waits for its answer. If the act moved nobody,
    /// what was typed behind it is for the terminal shown; if it is refused,
    /// so is that, aloud.
    fn end_act(&mut self, act: &Act, result: crate::Result<()>) {
        if let Some(id) = act.switch {
            let shown = place(&self.terminal.live, self.terminal.link.generation)
                .filter(|_| result.is_ok())
                .map(|(target, _)| target);
            for view in self.board.terminals_mut(&mut self.terminal) {
                view.switch.end_unsent(id, shown.clone());
            }
        }
        if let Err(error) = result {
            self.terminal.live.status = error.to_string();
            self.show_unsent(error.to_string());
        }
    }
}

#[cfg(all(test, unix))]
#[path = "kept_tests.rs"]
mod tests;
