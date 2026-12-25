//! Agents in the terminals of Herdr 1 and herdr-core: what each does, and a
//! question for the devices when one waits and no other source can ask for it.
//!
//! Herdr tells that an agent waits, not what it asks. Such a question is
//! therefore only shown: it carries the end of the screen, takes no answer, and
//! the app opens the terminal instead. A source that hears an agent directly
//! says so with [`Claims`], and this one stays silent about that terminal.

mod claims;
mod question;
mod waits;

pub use claims::{Claim, Claims, Search};

use crate::{
    clock::SharedClock,
    herdr::{
        directory::{AllUnreadable, Directory},
        discover::{self, Places},
        locate::Locator,
    },
    source::{AgentKey, SourceEvent, SourceName},
    terminals::Terminals,
};
use std::{
    collections::{BTreeSet, HashMap},
    path::PathBuf,
    sync::Arc,
    time::Duration,
};
use tokio::{
    sync::{mpsc, watch},
    task::{Id, JoinSet},
};
use waits::{Look, Timing, Waits};

/// How this source behaves; [`Settings::default`] is for a real host.
#[derive(Clone, Debug)]
pub struct Settings {
    pub places: Places,
    /// How long another source has to claim a waiting agent.
    pub grace: Duration,
    /// Between two looks at the screen of an agent that still waits.
    pub look: Duration,
    /// How long a question is offered.
    pub lifetime: Duration,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            places: Places::of_this_process(),
            grace: Duration::from_millis(1_500),
            look: Duration::from_millis(700),
            lifetime: Duration::from_secs(24 * 60 * 60),
        }
    }
}

/// The running source. Its tasks end when this is dropped.
#[derive(Debug)]
pub struct HerdrSource {
    claims: Claims,
    directory: Directory,
    locator: Locator,
    terminals: Terminals,
    _tasks: JoinSet<()>,
}

impl HerdrSource {
    /// Starts following every server, from inside a Tokio runtime. The first
    /// event is the list of agents. Events wait when the origin is behind, so
    /// none is lost and this source never reports a gap.
    pub fn start(
        settings: Settings,
        clock: SharedClock,
        events: mpsc::Sender<SourceEvent>,
    ) -> Self {
        let directory = Directory::default();
        let terminals = Terminals::new(directory.clone());
        let (locator, extra) = Locator::new(directory.clone());
        let claims = Claims::default();
        let mut tasks = JoinSet::new();
        let watcher = Watcher {
            directory: directory.clone(),
            terminals: terminals.clone(),
            covered: claims.subscribe(),
            waits: Waits::new(Timing::of(&settings)),
            clock,
            events,
        };
        tasks.spawn(watcher.run());
        let following = discover::run(settings.places, directory.clone(), extra);
        tasks.spawn(async move { match following.await {} });
        Self {
            claims,
            directory,
            locator,
            terminals,
            _tasks: tasks,
        }
    }

    /// Where other sources say which agents they ask for.
    pub fn claims(&self) -> Claims {
        self.claims.clone()
    }

    /// The latest state of every agent, for sources that must know when one
    /// stops waiting, and for the `status` command.
    pub fn directory(&self) -> Directory {
        self.directory.clone()
    }

    /// Names the terminal a program runs in.
    pub fn locator(&self) -> Locator {
        self.locator.clone()
    }

    /// Screens and input for the open app.
    pub fn terminals(&self) -> Terminals {
        self.terminals.clone()
    }
}

/// A server that is replaced can be odd for a moment.
const ODD: Duration = Duration::from_secs(5);

/// One event for each server that was followed and cannot be read for a while,
/// and when to look again, in milliseconds.
fn missed(all: &AllUnreadable, noted: &mut BTreeSet<PathBuf>) -> (Vec<SourceEvent>, Option<u64>) {
    noted.retain(|socket| all.contains_key(socket));
    let (mut events, mut next) = (Vec::new(), None);
    for (socket, server) in all.iter().filter(|(_, server)| server.was_followed) {
        if noted.contains(socket) {
            continue;
        }
        let left = ODD.saturating_sub(server.since.elapsed());
        if left.is_zero() {
            noted.insert(socket.clone());
            let source = SourceName::Herdr;
            events.push(SourceEvent::Unreadable { source });
        } else {
            let left = u64::try_from(left.as_millis()).unwrap_or(u64::MAX);
            next = Some(next.map_or(left, |next: u64| next.min(left)).max(1));
        }
    }
    (events, next)
}

/// The one task that decides what to report, in order.
struct Watcher {
    directory: Directory,
    terminals: Terminals,
    covered: watch::Receiver<Arc<claims::Counts>>,
    waits: Waits,
    clock: SharedClock,
    events: mpsc::Sender<SourceEvent>,
}

impl Watcher {
    /// Runs until the origin is gone.
    async fn run(mut self) {
        let mut servers = self.directory.subscribe();
        let mut unreadable = self.directory.unreadable();
        // Those that the record has heard of.
        let mut noted: BTreeSet<PathBuf> = BTreeSet::new();
        let mut looks: JoinSet<question::Seen> = JoinSet::new();
        let mut started: HashMap<Id, Look> = HashMap::new();
        loop {
            let now = self.clock.mono_ms();
            let agents: Vec<_> = servers
                .borrow_and_update()
                .values()
                .flat_map(|server| server.agents.iter().cloned())
                .collect();
            let covered = self.covered.borrow_and_update().clone();
            let events = self
                .waits
                .update(&agents, |key: &AgentKey| covered.has(key), now);
            if !self.report(events).await {
                return;
            }
            for look in self.waits.start_looks(now, covered.is_searching()) {
                let task = looks.spawn(question::look(self.terminals.clone(), look.clone()));
                started.insert(task.id(), look);
            }
            let (news, next) = missed(&unreadable.borrow_and_update(), &mut noted);
            if !self.report(news).await {
                return;
            }
            let due = self.waits.due().map(|due| due.saturating_sub(now));
            let due = due.into_iter().chain(next).min();
            let timer = async {
                match due {
                    Some(wait) => tokio::time::sleep(Duration::from_millis(wait)).await,
                    None => std::future::pending().await,
                }
            };
            tokio::select! {
                changed = servers.changed() => if changed.is_err() { return },
                changed = unreadable.changed() => if changed.is_err() { return },
                changed = self.covered.changed() => if changed.is_err() { return },
                () = timer => {}
                () = self.events.closed() => return,
                Some(ended) = looks.join_next_with_id(), if !looks.is_empty() => {
                    // Whatever became of the look, the agent still waits.
                    let (id, seen) = match ended {
                        Ok(ended) => ended,
                        Err(broken) => (broken.id(), question::Seen::Nothing),
                    };
                    let Some(look) = started.remove(&id) else { continue };
                    let events = self.waits.looked(&look, seen, self.clock.mono_ms());
                    if !self.report(events).await {
                        return;
                    }
                }
            }
        }
    }

    /// Hands events over in order; waits when the origin is behind.
    async fn report(&self, events: Vec<SourceEvent>) -> bool {
        for event in events {
            if self.events.send(event).await.is_err() {
                return false;
            }
        }
        true
    }
}
