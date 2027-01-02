//! The connections the deck reads: borrowed from the app's own sessions, or
//! made for an open deck (`shell/deck.rs` says which and why).
#[cfg(target_os = "ios")]
use crate::shell::herdr2_frame::HERDR2_SESSION;
use crate::{
    app::Smoke,
    ask::{
        book::{Book, Snapshot},
        deck::{Deck, press::Answer},
        journal::{Journal, Unfinished},
        ledger::{NotSent, State},
        worker::{Ended, Link, Plan},
    },
};
use sheprd_core_client::CoreBackend;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
    time::{Duration, Instant},
};

/// How long after one dial of a host the next may begin, by the number of
/// dials that failed since one was read: the last one for as long as an
/// answer to it has no end or the deck is open.
const RETRY: [Duration; 4] = [
    Duration::from_secs(5),
    Duration::from_secs(10),
    Duration::from_secs(30),
    Duration::from_secs(60),
];

/// Dials a host's `default` core for the deck alone.
pub(crate) type Dial = Arc<dyn Fn(&str) -> crate::Result<CoreBackend> + Send + Sync>;

#[derive(Clone, Debug, PartialEq, Eq)]
enum Source {
    /// The app's own session of this generation.
    Session(u64),
    /// A connection of the deck's.
    Own,
}

#[derive(Default)]
struct Host {
    book: Book,
    seen: u64,
    link: Option<(Source, Link)>,
    started: Option<Instant>,
    /// Dials in a row that were not read.
    failed: usize,
    /// Answers whose end is not known yet, from the last reading.
    unsettled: bool,
    /// Some of them are not written yet.
    writes: bool,
    /// Some answer, a delivered one too, can still turn out otherwise.
    followed: bool,
    loaded: bool,
    reading: bool,
}

/// How far a host's questions are read, for an empty deck's words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    Read,
    Loading,
    /// Connected, but there is no `default` core to read.
    NoSession,
    /// It could not be read; it is tried again.
    Failed,
    Offline,
}

pub(super) struct Links {
    /// Off in host tests and in Simulator QA launches that did not ask for
    /// the deck: their fixtures compare every request on the wire.
    pub(super) enabled: bool,
    pub(super) dial: Option<Dial>,
    /// The record on the device, once it was read: before that no host is.
    journal: Option<Journal>,
    /// Answers of earlier runs without an end, for hosts not read yet.
    unfinished: Vec<Unfinished>,
    hosts: BTreeMap<String, Host>,
}

impl Default for Links {
    fn default() -> Self {
        Self {
            enabled: !cfg!(test) && !crate::launch_restore::qa_launch(),
            dial: default_dial(),
            journal: None,
            unfinished: Vec::new(),
            hosts: BTreeMap::new(),
        }
    }
}

/// Over the transport every Herdr 2 link takes (ET or SSH, with the pinned
/// host keys). `hc connect` starts a server that is absent, so the host is
/// asked first, by the read-only query auto-connect uses.
fn default_dial() -> Option<Dial> {
    #[cfg(target_os = "ios")]
    {
        Some(Arc::new(|host| {
            if !crate::core::probe_running_spaces(host)?.contains(HERDR2_SESSION) {
                return Err(crate::Error::NoDefaultSession);
            }
            crate::core::connect(host, HERDR2_SESSION)
        }))
    }
    #[cfg(not(target_os = "ios"))]
    {
        None
    }
}

impl Links {
    /// The deck comes on the screen: a host is dialed again at once.
    pub(super) fn hurry(&mut self) {
        for host in self.hosts.values_mut() {
            host.failed = 0;
        }
    }

    /// Every host is read anew at the next poll.
    #[cfg(test)]
    pub(super) fn forget_hosts(&mut self) {
        self.hosts.clear();
    }

    /// A connection to `host` is read for the deck.
    pub(super) fn reads(&self, host: &str) -> bool {
        let link = self.hosts.get(host).and_then(|host| host.link.as_ref());
        link.is_some_and(|(_, link)| !link.ended())
    }

    /// Answers of an earlier run to `host` that no reading has settled yet.
    pub(super) fn unconfirmed(&self, host: &str) -> usize {
        let unfinished = self.unfinished.iter();
        unfinished
            .filter(|answer| answer.drawn.host == host && !answer.received)
            .count()
    }

    /// Written answers grow old while their host is away, too. Their time is
    /// the worker's, who dates them, and not the deck's clock.
    pub(super) fn tick(&self) {
        let now = Instant::now();
        for host in self.hosts.values() {
            host.book.tick(now);
        }
    }

    pub(super) fn hosts(&self) -> Vec<String> {
        self.hosts.keys().cloned().collect()
    }

    /// The record was read: hosts can be too.
    pub(super) fn begin(&mut self, journal: Journal, unfinished: Vec<Unfinished>) {
        self.journal = Some(journal);
        self.unfinished = unfinished;
    }

    /// Reads `backend`, the app's session of `generation`, for `host`.
    fn borrow(&mut self, host: &str, generation: u64, backend: CoreBackend, now: Instant) {
        self.start(host, Source::Session(generation), now, move || Ok(backend));
    }

    /// Dials `host`'s `default` core for the open deck.
    fn dial(&mut self, host: &str, now: Instant) {
        let Some(dial) = self.dial.clone() else {
            return;
        };
        let target = host.to_owned();
        // An ET session it starts is registered, so a changed setting of the
        // host ends it as well. Where etserver closes both this one and the
        // app's own, the host's cuts are counted twice.
        let generation = crate::link::next_generation();
        let connect = move || crate::et::registry::dialing(generation, || dial(&target));
        self.start(host, Source::Own, now, connect);
    }

    /// Starts reading unless the same source is being read, or ended just
    /// now.
    fn start(
        &mut self,
        name: &str,
        source: Source,
        now: Instant,
        connect: impl FnOnce() -> crate::Result<CoreBackend> + Send + 'static,
    ) {
        let Some(journal) = self.journal.clone() else {
            return;
        };
        let host = self.hosts.entry(name.to_owned()).or_default();
        let mine = |answer: &mut Unfinished| answer.drawn.host == name;
        let unfinished = self.unfinished.extract_if(.., mine).collect::<Vec<_>>();
        if !unfinished.is_empty() {
            host.unsettled |= unfinished.iter().any(|answer| !answer.received);
            host.followed = true;
            host.book.adopt(unfinished);
        }
        if let Some((held, link)) = &host.link
            && *held == source
        {
            let wait = RETRY[host.failed.min(RETRY.len() - 1)];
            let recent = host
                .started
                .is_some_and(|at| now.saturating_duration_since(at) < wait);
            if !link.ended() || recent {
                return;
            }
            host.failed = if host.loaded { 0 } else { host.failed + 1 };
        }
        let plan = Plan::new(source == Source::Own);
        // A dial leaves a copy of its key on its thread (core/dial.rs). This
        // one is never bound to a generation, so only the copy goes.
        let retired = name.to_owned();
        let ending = move || crate::host_settings::authority::owner().retire(&retired, 0);
        host.link = Link::start(plan, host.book.clone(), journal, connect, ending)
            .inspect_err(|error| tracing::warn!(%error, "answer deck reader"))
            .ok()
            .map(|link| (source, link));
        host.started = Some(now);
    }

    /// Newer readings go into `deck`; true when there were some.
    pub(super) fn take_readings(&mut self, deck: &mut Deck) -> bool {
        let mut news = false;
        for (name, host) in &mut self.hosts {
            if let Some(snapshot) = host.book.since(&mut host.seen) {
                host.note(&snapshot);
                deck.read(name, snapshot);
                news = true;
            }
        }
        news
    }

    /// Puts `answer` in the ledger and hands it to its host's worker; the
    /// ledger's ticket.
    pub(super) fn send(&mut self, answer: &Answer) -> Result<u64, NotSent> {
        let host = self
            .hosts
            .get_mut(&answer.drawn.host)
            .ok_or(NotSent::LinkLost)?;
        let answer_id = crate::ask::random_id().map_err(|error| {
            tracing::warn!(%error, "answer id");
            NotSent::Record
        })?;
        let raw = answer.card.raw.clone();
        let (drawn, reply) = (answer.drawn.clone(), answer.reply.clone());
        let ticket = host
            .book
            .queue(answer_id, raw, drawn, reply)
            .ok_or(NotSent::Busy)?;
        host.unsettled = true;
        host.followed = true;
        host.writes = true;
        host.failed = 0;
        let taken = host
            .link
            .as_ref()
            .is_some_and(|(_, link)| link.answer(ticket));
        if !taken {
            host.book.refuse(ticket, NotSent::LinkLost);
        }
        Ok(ticket)
    }

    /// The deck itself lists the terminals of the `default` session of `host`.
    pub(super) fn lists_default(&self, host: &str) -> bool {
        self.hosts
            .get(host)
            .is_some_and(|host| host.loaded && matches!(host.link, Some((Source::Own, _))))
    }

    /// Whether an answer to `host` still waits to be written.
    pub(super) fn writes(&self, host: &str) -> bool {
        self.hosts.get(host).is_some_and(|host| host.writes)
    }

    /// Asks for the unconfirmed answer `ticket` back.
    pub(super) fn take_back(&self, host: &str, ticket: u64) -> bool {
        let link = self.hosts.get(host).and_then(|host| host.link.as_ref());
        link.is_some_and(|(_, link)| link.take_back(ticket))
    }

    /// The answer `ticket` is recorded; its host's ledger can forget it.
    pub(super) fn done(&mut self, host: &str, ticket: u64) {
        if let Some(host) = self.hosts.get_mut(host) {
            host.book.done(ticket);
        }
    }

    pub(super) fn reach(&self, host: &str, connected: bool) -> Reach {
        match self.hosts.get(host) {
            Some(host) if host.loaded => Reach::Read,
            Some(Host {
                link: Some((_, link)),
                ..
            }) if link.ended() && connected => match link.why() {
                Some(Ended::NoSession) => Reach::NoSession,
                _ => Reach::Failed,
            },
            Some(Host { link: Some(_), .. }) => Reach::Loading,
            _ if connected => Reach::Loading,
            _ => Reach::Offline,
        }
    }
}

impl Host {
    fn note(&mut self, snapshot: &Snapshot) {
        self.loaded = snapshot.loaded;
        self.reading = snapshot.boot.is_some();
        self.unsettled = snapshot
            .answers
            .iter()
            .any(|entry| entry.state.on_the_way());
        self.followed = snapshot.answers.iter().any(|entry| !entry.state.settled());
        if self.loaded {
            self.failed = 0;
        }
        self.writes = snapshot
            .answers
            .iter()
            .any(|entry| matches!(entry.state, State::Queued | State::Writing));
    }
}

impl Smoke {
    /// Starts and ends the deck's readings as the app's connections and the
    /// deck come and go. Every poll; nothing here waits.
    pub(super) fn sync_deck_links(&mut self, now: Instant) {
        if !self.shell.deck.links.enabled {
            return;
        }
        let open = self.answer_deck_open();
        let mut wanted = BTreeSet::new();
        let mut borrowed = Vec::new();
        for view in self.board.terminals(&self.terminal) {
            let host = view.reconnect.target.clone();
            if host.is_empty() || !view.core_mode || view.reconnect.suspended {
                continue;
            }
            let backend = view.core.as_ref().and_then(|core| core.backend());
            if Self::shows_default(view)
                && let Some(backend) = backend
            {
                borrowed.push((host.clone(), view.link.generation, backend));
                wanted.insert(host);
            } else if view.live.connected {
                // Its answers are followed to their receipt after the deck
                // closed, and after the app went on to another space.
                let links = &mut self.shell.deck.links;
                let pending = links.hosts.get(&host).is_some_and(|host| host.unsettled);
                if open || pending {
                    links.dial(&host, now);
                    wanted.insert(host);
                }
            }
        }
        let links = &mut self.shell.deck.links;
        for (host, generation, backend) in borrowed {
            links.borrow(&host, generation, backend, now);
        }
        for (name, host) in &mut links.hosts {
            if !wanted.contains(name) {
                host.link = None;
            }
            if let Some((_, link)) = &host.link {
                link.set_open(open);
            }
        }
        // A host without a reading stays while an answer to it is not
        // settled: its next connection says what became of it.
        links
            .hosts
            .retain(|name, host| wanted.contains(name) || host.followed || host.reading);
        let kept = links.hosts.keys().cloned().collect::<BTreeSet<_>>();
        self.shell
            .deck
            .deck
            .keep(|host| kept.contains(host) || self.setup.hosts.iter().any(|h| h == host));
    }
}
