//! Esc to an agent without moving the focus. It never goes through the
//! selected terminal's input, so nothing the person is typing is lost.
use super::{actions::AgentTarget, feed};
use crate::{
    Error, Result,
    app::Smoke,
    core::escape::{Elsewhere, Outcome, Reply, elsewhere},
    link::escape::Escape,
    shell::{HerdrKind, herdr2_frame::session::split_pane_identity, sidebar::AgentIdentity},
};
use gpui::Context;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::mpsc,
};
use yebisu_parity::inbox::{AgentKey, ESC_PENDING, EscGuard, EscRequest};

/// How long a row says what came of its Esc.
const NOTE_MS: u64 = 2_000;
/// Most Esc on their way to a Herdr 2 core at once; others wait their turn.
const ON_THE_WAY: usize = 4;

/// Every Esc between the swipe and its outcome.
#[derive(Debug)]
pub(super) struct Escapes {
    guard: EscGuard,
    /// The connection each waiting row was drawn from.
    asked: BTreeMap<AgentKey, u64>,
    /// Handed to a Herdr 2 worker or thread, whose outcome is still to come:
    /// it always comes, `Reply` sends one when it is dropped.
    on_the_way: BTreeSet<AgentKey>,
    outcomes: mpsc::Receiver<Outcome>,
    sender: mpsc::SyncSender<Outcome>,
    /// What a row says until a time.
    notes: BTreeMap<AgentKey, (&'static str, u64)>,
}

impl Default for Escapes {
    fn default() -> Self {
        let (sender, outcomes) = mpsc::sync_channel(ESC_PENDING);
        Self {
            guard: EscGuard::default(),
            asked: BTreeMap::new(),
            on_the_way: BTreeSet::new(),
            outcomes,
            sender,
            notes: BTreeMap::new(),
        }
    }
}

impl Escapes {
    fn note(&mut self, key: &AgentKey, text: &'static str, now: u64) {
        self.notes
            .insert(key.clone(), (text, now.saturating_add(NOTE_MS)));
    }

    /// What `id`'s row says instead of its status.
    pub(super) fn says(&self, id: &AgentIdentity) -> Option<&'static str> {
        let key = feed::key(id);
        if self.on_the_way.contains(&key) {
            return Some("Sending Esc");
        }
        self.notes.get(&key).map(|(text, _)| *text)
    }

    pub(super) fn forget(&mut self, host: &str) {
        let keys = self.asked.keys().chain(self.notes.keys());
        let lists = keys
            .filter(|key| feed::saved_host(&key.host) == host)
            .map(|key| (key.host.clone(), key.herdr))
            .collect::<Vec<_>>();
        for (list, herdr) in lists {
            self.guard.forget(&list, herdr);
            let other = |key: &AgentKey| key.host != list || key.herdr != herdr;
            self.asked.retain(|key, _| other(key));
            self.notes.retain(|key, _| other(key));
        }
    }
}

/// One attempt to send.
enum Sent {
    /// The link took it.
    Now,
    /// A worker or a thread has it and will say what came of it.
    OnTheWay,
    /// Its link is busy.
    Later,
}

impl Smoke {
    /// Queues one Esc for a row that `agent_target_current` accepted. A
    /// second one within half a second is dropped.
    pub(super) fn ask_escape(
        &mut self,
        target: &AgentTarget,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        let now = self.inbox_now(cx);
        let key = feed::key(&target.id);
        let escapes = &mut self.shell.inbox.escapes;
        // A slow one is still the answer to this wish.
        if escapes.on_the_way.contains(&key) {
            return Ok(());
        }
        match escapes.guard.ask(&key, &target.epoch, now) {
            Ok(()) => {}
            Err(yebisu_parity::Error::AlreadySent) => return Ok(()),
            Err(error) => return Err(error.into()),
        }
        escapes.asked.insert(key, target.generation);
        self.send_escapes(now);
        Ok(())
    }

    /// Sends what waits, takes the outcomes that came back and clears old
    /// notes; true when a row changed.
    pub(super) fn poll_escapes(&mut self, now: u64) -> bool {
        let escapes = &mut self.shell.inbox.escapes;
        let before = escapes.notes.len();
        escapes.notes.retain(|_, (_, until)| now < *until);
        let mut changed = escapes.notes.len() != before;
        while let Ok((key, result)) = self.shell.inbox.escapes.outcomes.try_recv() {
            self.shell.inbox.escapes.on_the_way.remove(&key);
            self.escape_came_back(&key, result, now);
            changed = true;
        }
        self.send_escapes(now) || changed
    }

    fn escape_came_back(&mut self, key: &AgentKey, result: Result<()>, now: u64) {
        let text = match result {
            Ok(()) => "Esc sent",
            Err(Error::EscUnsure) => {
                self.terminal.live.status = Error::EscUnsure.to_string();
                "Esc unconfirmed"
            }
            Err(error) => {
                self.terminal.live.status = error.to_string();
                "Esc not sent"
            }
        };
        self.shell.inbox.escapes.note(key, text, now);
    }

    fn send_escapes(&mut self, now: u64) -> bool {
        let turn = self.shell.inbox.escapes.guard.take(now);
        let changed = !turn.due.is_empty() || !turn.expired.is_empty();
        for old in turn.expired {
            self.shell.inbox.escapes.asked.remove(&old.key);
            let busy = Error::Ssh("The host is busy; Esc not sent".into());
            self.escape_came_back(&old.key, Err(busy), now);
        }
        for request in turn.due {
            let asked = self.shell.inbox.escapes.asked.remove(&request.key);
            match self.send_escape(&request, asked) {
                Ok(Sent::Now) => self.escape_came_back(&request.key, Ok(()), now),
                Ok(Sent::OnTheWay) => {
                    self.shell.inbox.escapes.on_the_way.insert(request.key);
                }
                Ok(Sent::Later) => {
                    let escapes = &mut self.shell.inbox.escapes;
                    let key = request.key.clone();
                    if escapes.guard.keep(request).is_ok()
                        && let Some(generation) = asked
                    {
                        escapes.asked.insert(key, generation);
                    }
                }
                Err(error) => self.escape_came_back(&request.key, Err(error), now),
            }
        }
        changed
    }

    fn send_escape(&self, request: &EscRequest, asked: Option<u64>) -> Result<Sent> {
        let stale = || Error::Ssh("The agent's row changed; Esc not sent".into());
        let key = &request.key;
        let generation = asked.ok_or_else(stale)?;
        let list = (key.host.clone(), key.herdr);
        if self.shell.inbox.live.get(&list) != Some(&request.epoch) {
            return Err(stale());
        }
        let id = feed::identity(key);
        let terminal = self
            .terminal_for(&id.host, id.kind)
            .filter(|terminal| terminal.live.connected && terminal.link.generation == generation)
            .ok_or_else(stale)?;
        if id.kind == HerdrKind::Herdr1 {
            return Ok(
                match terminal
                    .link
                    .send_escape(&request.epoch, generation, &id.pane)?
                {
                    Escape::Sent => Sent::Now,
                    Escape::Busy => Sent::Later,
                },
            );
        }
        let core = terminal.core.as_ref().ok_or_else(stale)?;
        let escapes = &self.shell.inbox.escapes;
        if escapes.on_the_way.len() >= ON_THE_WAY {
            return Ok(Sent::Later);
        }
        let reply = Reply::new(key.clone(), escapes.sender.clone());
        let (session, address) = split_pane_identity(&id.pane);
        if session == core.name() {
            let command = crate::core::Command::SendEscape {
                address: address.to_owned(),
                reply,
            };
            // A command that the queue refuses is dropped, and its reply says
            // that nothing was sent.
            let _ = core.send(command);
            return Ok(Sent::OnTheWay);
        }
        // The reply answers for a thread that did not start, too.
        let _ = elsewhere(
            &id.host,
            Elsewhere {
                session: session.to_owned(),
                core_id: request.epoch.clone(),
                address: address.to_owned(),
            },
            reply,
        );
        Ok(Sent::OnTheWay)
    }
}
