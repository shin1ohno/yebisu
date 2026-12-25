//! The satellite's link: it dials, runs one session after another, and never
//! gives up. The origin of this host does not notice any of it.

use super::{
    Error, Result, Why,
    dial::{Caller, Target, dial},
    membership::{Joined, Membership, News},
    mirror::Mirror,
    session::Session,
};
use crate::{
    auth::Age,
    clock::SharedClock,
    config::Identity,
    origin::{OriginEvent, OriginHandle},
    record::RecordHandle,
};
use serde::{Deserialize, Serialize};
use std::{net::SocketAddr, sync::Arc, time::Duration};
use tokio::{
    sync::{mpsc, watch},
    time::{Instant, sleep},
};
use yebisu_bell_core::{card::Card, fleet::Counts};

/// Between two attempts, growing from the first to the last. A hub that is
/// started again is found within seconds, and one that is off costs nothing.
const PAUSES: [Duration; 5] = [
    Duration::from_millis(100),
    Duration::from_millis(500),
    Duration::from_secs(1),
    Duration::from_secs(2),
    Duration::from_secs(4),
];
/// A hub that does not know this host changes its mind only by hand.
const UNWANTED: Duration = Duration::from_secs(20);
/// A session that lasted for so long was a good one: the hub believed the
/// snapshot, and only the network broke.
const LASTED: Duration = Duration::from_secs(3);

/// How this host stands with its hub.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", tag = "state")]
pub enum HubLink {
    /// `yebisu-bell join` was not used yet.
    #[default]
    NotJoined,
    Connected {
        hub: String,
        since_ms: u64,
    },
    /// Questions of this host reach no device.
    Down {
        hub: String,
        since_ms: u64,
        /// Why the last attempt failed.
        why: String,
    },
}

pub(crate) struct Link {
    /// The name this host goes by.
    pub(crate) name: watch::Receiver<String>,
    pub(crate) identity: Identity,
    pub(crate) clock: SharedClock,
    pub(crate) membership: Arc<Membership>,
    pub(crate) record: RecordHandle,
    /// This host's own origin.
    pub(crate) origin: OriginHandle,
    pub(crate) events: mpsc::Receiver<OriginEvent>,
    /// Whether the hub may type into this host's terminals. Only the hub can
    /// tell who is typing, so this trusts it with every command.
    pub(crate) typing: bool,
    /// Where the owner says that the hub is.
    pub(crate) hub: Vec<String>,
    /// The only address to dial, for the test runner.
    pub(crate) dial: Option<SocketAddr>,
    pub(crate) status: watch::Sender<HubLink>,
    pub(crate) local: watch::Sender<Local>,
}

/// What is going on at this host, for its own commands.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Local {
    pub(crate) cards: Vec<Card>,
    pub(crate) agents: Counts,
}

/// What ended a wait for the hub.
enum Woken {
    Line(Box<super::dial::Line>),
    Failed(Error),
    /// The membership is another one now.
    Changed,
    /// The origin has ended.
    Over,
}

impl Link {
    /// Runs until the origin ends.
    pub(crate) async fn run(mut self) {
        let mut mirror = Mirror::default();
        let mut changes = self.membership.changes();
        let mut failures = 0;
        let mut age = Age::new(&*self.clock);
        loop {
            changes.borrow_and_update();
            let joined = self.membership.current();
            self.tell(joined.as_ref(), None);
            let woken = self
                .wait(
                    joined.as_ref(),
                    &mut mirror,
                    &mut changes,
                    &mut age,
                    failures,
                )
                .await;
            let (line, joined) = match (woken, joined) {
                (Woken::Over, _) => return,
                (Woken::Line(line), Some(joined)) => (line, joined),
                (Woken::Failed(error), joined) => {
                    self.tell(joined.as_ref(), Some(&error));
                    failures = match error {
                        Error::Refused(Why::NotLinked) => usize::MAX,
                        _ => failures.saturating_add(1).min(PAUSES.len()),
                    };
                    continue;
                }
                (Woken::Changed | Woken::Line(_), _) => {
                    failures = 0;
                    continue;
                }
            };
            let began = Instant::now();
            let ended = self.session(*line, &joined, &mut mirror, &mut changes, &mut age);
            let ended = ended.await;
            self.membership.offline();
            // How far the hub's copy goes.
            let _ = self.membership.keep().await;
            self.tell(Some(&joined), ended.as_ref().err());
            failures = if began.elapsed() > LASTED {
                0
            } else {
                failures.saturating_add(1).min(PAUSES.len())
            };
        }
    }

    /// Dials until something happens, and keeps the mirror true meanwhile.
    async fn wait(
        &mut self,
        joined: Option<&Joined>,
        mirror: &mut Mirror,
        changes: &mut watch::Receiver<u64>,
        age: &mut Age,
        failures: usize,
    ) -> Woken {
        let name = self.name.borrow().clone();
        let (identity, name, clock) = (&self.identity, &name, &self.clock);
        let only = self.dial.map(|address| vec![format!("https://{address}")]);
        let dialling = async {
            let Some(joined) = joined else {
                return std::future::pending().await;
            };
            if let Some(times) = failures.checked_sub(1) {
                sleep(PAUSES.get(times).copied().unwrap_or(UNWANTED)).await;
            }
            let addresses = only.unwrap_or_else(|| {
                let mut all = self.hub.clone();
                let known = joined.addresses().into_iter();
                all.extend(known.filter(|address| !self.hub.contains(address)));
                all
            });
            let to = Target {
                addresses: &addresses,
                fingerprint: joined.fingerprint(),
                hub: Some(joined.hub),
            };
            let caller = Caller {
                identity,
                name,
                join: None,
            };
            dial(&to, &caller, &**clock, age).await
        };
        tokio::pin!(dialling);
        loop {
            tokio::select! {
                event = self.events.recv() => match event {
                    Some(event) => {
                        mirror.take(&event);
                        show(&self.local, mirror);
                    }
                    None => return Woken::Over,
                },
                _ = changes.changed() => return Woken::Changed,
                line = &mut dialling => return match line {
                    Ok(line) => Woken::Line(Box::new(line)),
                    Err(error) => Woken::Failed(error),
                },
            }
        }
    }

    async fn session(
        &mut self,
        line: super::dial::Line,
        joined: &Joined,
        mirror: &mut Mirror,
        changes: &mut watch::Receiver<u64>,
        age: &mut Age,
    ) -> Result<()> {
        let news = self.membership.known(line.known);
        note(&self.membership, &self.record, news).await;
        let copies = self.record.copies();
        // A question from before this membership is none of its hub's business.
        copies.forget_before(joined.joined_ms);
        copies.taken(joined.lines_sent());
        self.status.send_replace(HubLink::Connected {
            hub: joined.hub_name.clone(),
            since_ms: self.clock.wall_ms(),
        });
        let session = Session {
            clock: &*self.clock,
            membership: &self.membership,
            record: &self.record,
            origin: &self.origin,
            typing: self.typing,
            local: &self.local,
        };
        tokio::select! {
            ended = session.run(line.reading, line.writing, line.transit, age, &mut self.events, mirror) => ended,
            _ = changes.changed() => Ok(()),
        }
    }

    /// Shows how the link stands; `why` it broke or could not be opened.
    fn tell(&self, joined: Option<&Joined>, why: Option<&Error>) {
        let now_ms = self.clock.wall_ms();
        self.status.send_modify(|status| {
            let Some(joined) = joined else {
                *status = HubLink::NotJoined;
                return;
            };
            let (since_ms, before) = match status {
                HubLink::Down { since_ms, why, .. } => (*since_ms, Some(std::mem::take(why))),
                HubLink::Connected { .. } | HubLink::NotJoined => (now_ms, None),
            };
            let why = why.map(ToString::to_string).or(before);
            *status = HubLink::Down {
                hub: joined.hub_name.clone(),
                since_ms,
                why: why.unwrap_or_else(|| "it is being dialled".to_owned()),
            };
        });
    }
}

/// Writes down what came of a list of the hub. It holds already.
pub(super) async fn note(membership: &Arc<Membership>, record: &RecordHandle, news: News) {
    if let Some(accepted) = news.accepted {
        let _ = record.append(accepted.line()).await;
    }
    if news.changed {
        let _ = membership.keep().await;
    }
}

pub(super) fn show(local: &watch::Sender<Local>, mirror: &Mirror) {
    let agents = Counts::of(mirror.agents());
    local.send_if_modified(|shown| {
        let changed = shown.agents != agents || shown.cards != mirror.cards();
        if changed {
            shown.agents = agents;
            shown.cards = mirror.cards().to_vec();
        }
        changed
    });
}
