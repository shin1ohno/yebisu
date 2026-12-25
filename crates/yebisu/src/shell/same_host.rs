//! One machine saved under two addresses is one host in the lists
//! (herdr-app#1987). Two connections are folded when the saved hosts are one
//! account (`hosts::accounts`: the pinned keys, never the host's word), both
//! were dialed under the keys that are pinned now, and the Herdr on both
//! reports the same identity: the core id of Herdr 2, the boot id of Herdr 1.
//! A core id is kept on the disk, so a copied machine has it too, with the
//! same host key: two Herdr 2 whose terminals run as other processes are two
//! machines.
//!
//! The rows of the better route are drawn as they are and the other route's
//! are left out; nothing is mixed, so every row keeps the host, boot ID and
//! generation of the one connection it came from, and a tap goes there.
//! Nothing is remembered: once that route drops, the other one leads.
use super::{
    HerdrKind,
    sidebar::model::{HostEntry, HostLink, OfflineReason, host_link},
};
use crate::{app::Smoke, board::snapshot, terminal_view::TerminalView};
use std::collections::BTreeMap;

/// A connection whose spaces another route of the same machine shows.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Fold {
    host: String,
    kind: HerdrKind,
    /// The saved host whose rows stand for this one.
    lead: String,
    /// The lead is connected. While neither is, this host keeps its own row,
    /// without spaces: the person may need this address to connect.
    connected: bool,
}

/// The folded connections of one drawn list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Folds(Vec<Fold>);

/// What a Herdr says it is.
#[derive(Default)]
struct Identity {
    /// The id by session name (Herdr 1 has one, unnamed).
    ids: BTreeMap<String, String>,
    /// The session whose terminals `pids` names.
    current: String,
    /// The process of each terminal of the machine itself; empty if unknown.
    pids: BTreeMap<String, i32>,
}

/// The terminals both list run as other processes. One alone may have been
/// started again between the two lists.
fn other_processes(a: &Identity, b: &Identity) -> bool {
    if a.current != b.current {
        return false;
    }
    let shared = a
        .pids
        .iter()
        .filter_map(|(t, pid)| Some((pid, b.pids.get(t)?)));
    let (equal, other): (Vec<_>, Vec<_>) = shared.partition(|(a, b)| a == b);
    other.len() > equal.len()
}

/// The same Herdr answers on both: a session with the same id, and none
/// whose id differs.
fn same_herdr(a: &Identity, b: &Identity) -> bool {
    if other_processes(a, b) {
        return false;
    }
    let mut shared = a
        .ids
        .iter()
        .filter_map(|(name, id)| Some((id, b.ids.get(name)?)));
    let mut any = false;
    shared.all(|(a, b)| {
        any = true;
        a == b
    }) && any
}

impl TerminalView {
    fn identity(&self) -> Identity {
        if !self.core_mode {
            let boot = if self.live.connected {
                snapshot(&self.live).map(|snapshot| snapshot.boot_id.clone())
            } else {
                self.listed.boot.clone()
            };
            let boot = boot.filter(|boot| !boot.is_empty());
            return Identity {
                ids: boot.map(|boot| (String::new(), boot)).into_iter().collect(),
                ..Identity::default()
            };
        }
        let mut rows = self.listed.rows.clone();
        let mut own = self.listed.core_id.clone();
        let mut current = self.listed.current.as_str();
        let mut pids = self.listed.pids.clone();
        if self.live.connected
            && let Some(core) = &self.core
        {
            let listed = core.sessions(self.live.input_epoch);
            if !listed.is_empty() {
                rows = listed;
            }
            let id = core.core_id();
            let now = core.pids();
            // Before its first list, what the same core listed last.
            if !now.is_empty() || id != own || core.name() != current {
                pids = now;
            }
            own = id;
            current = core.name();
        }
        pids.retain(|terminal, _| crate::core::other_machine(terminal).is_none());
        let ids = rows
            .into_iter()
            .filter(|row| row.confirmed)
            .filter_map(|row| {
                let id = if row.name == current {
                    own.clone().or(row.core_id)
                } else {
                    row.core_id
                };
                Some((row.name, id.filter(|id| !id.is_empty())?))
            })
            .collect();
        Identity {
            ids,
            current: current.to_owned(),
            pids,
        }
    }
}

impl Smoke {
    /// Whether `view` can lead: it is connected, or it is on screen and on
    /// its way to another space, which must not hand its rows over for the
    /// second that takes. A link that ended and is dialed again is not.
    fn leads(&self, view: &TerminalView) -> bool {
        let dialing = view.core.as_ref().is_some_and(|core| !core.finished());
        host_link(&view.live) == HostLink::Connected
            || (std::ptr::eq(view, &self.terminal) && dialing && !view.redial.retried())
    }

    /// The connections the lists leave out now. The better route leads: a
    /// connected one, then the one on screen, then the host with more
    /// connections, then the Hosts order.
    pub(crate) fn same_host_folds(&self) -> Folds {
        let accounts = &self.setup.accounts;
        let views = self
            .board
            .terminals(&self.terminal)
            .filter(|view| {
                let host = &view.reconnect.target;
                // The demo is no saved host; its made-up core is nobody else's.
                let dialed = if view.live.connected {
                    view.link.trust
                } else {
                    view.listed.trust
                };
                accounts.several(host, dialed) && !super::demo::is(host)
            })
            .collect::<Vec<_>>();
        let host = |view: &TerminalView| view.reconnect.target.clone();
        let mut candidates = views
            .iter()
            .filter(|view| {
                views.iter().any(|other| {
                    accounts.same(&view.reconnect.target, &other.reconnect.target)
                        && view.core_mode == other.core_mode
                })
            })
            .map(|view| {
                let linked = views
                    .iter()
                    .filter(|other| {
                        other.live.connected && other.reconnect.target == view.reconnect.target
                    })
                    .count();
                let saved = self.setup.hosts.iter();
                let rank = (
                    !self.leads(view),
                    view.reconnect.target != self.terminal.reconnect.target,
                    std::cmp::Reverse(linked),
                    saved
                        .clone()
                        .position(|saved| *saved == view.reconnect.target)
                        .unwrap_or(usize::MAX),
                );
                (rank, *view, view.identity())
            })
            .collect::<Vec<_>>();
        candidates.sort_by_key(|(rank, ..)| *rank);
        let mut leads: Vec<(&TerminalView, Identity)> = Vec::new();
        let mut folds = Vec::new();
        for (_, view, identity) in candidates {
            let lead = leads.iter().find(|(lead, theirs)| {
                lead.core_mode == view.core_mode
                    && accounts.same(&lead.reconnect.target, &view.reconnect.target)
                    && same_herdr(theirs, &identity)
            });
            match lead {
                Some((lead, _)) => folds.push(Fold {
                    host: host(view),
                    kind: view.herdr_kind(),
                    lead: host(lead),
                    connected: self.leads(lead),
                }),
                None => leads.push((view, identity)),
            }
        }
        Folds(folds)
    }
}

impl Folds {
    fn of(&self, host: &str, kind: HerdrKind) -> Option<&Fold> {
        self.0
            .iter()
            .find(|fold| fold.host == host && fold.kind == kind)
    }

    /// The host whose rows show what this connection lists.
    pub(crate) fn lead<'a>(&'a self, host: &'a str, kind: HerdrKind) -> &'a str {
        self.of(host, kind).map_or(host, |fold| &fold.lead)
    }

    /// The other hosts whose connection of `kind` the rows of `lead` show.
    pub(crate) fn routes(&self, lead: &str, kind: HerdrKind) -> impl Iterator<Item = &str> {
        let folds = self.0.iter();
        folds
            .filter(move |fold| fold.lead == lead && fold.kind == kind)
            .map(|fold| fold.host.as_str())
    }

    /// `host` is shown by a connected route: a connection of its own that is
    /// not connected and lists nothing needs no row.
    pub(crate) fn covers(&self, host: &str) -> bool {
        self.0
            .iter()
            .any(|fold| fold.host == host && fold.connected)
    }

    /// Whether the connection of `kind` to `host` has a row.
    pub(crate) fn shows(&self, host: &str, kind: HerdrKind, connected: bool, lists: bool) -> bool {
        match self.of(host, kind) {
            Some(fold) => !fold.connected,
            None => connected || lists || !self.covers(host),
        }
    }

    /// Whether the spaces and agents of the connection are drawn as its own.
    pub(crate) fn lists(&self, host: &str, kind: HerdrKind) -> bool {
        self.of(host, kind).is_none()
    }

    /// Leaves each space and agent of a machine once in `hosts`.
    pub(crate) fn apply(&self, hosts: &mut Vec<HostEntry>) {
        if self.0.is_empty() {
            return;
        }
        for entry in hosts.iter_mut() {
            if !self.lists(&entry.host, entry.kind) {
                entry.spaces.clear();
                entry.agents.clear();
                entry.machine_terminals.clear();
            }
        }
        hosts.retain(|entry| {
            let connected = entry.link == HostLink::Connected;
            self.shows(&entry.host, entry.kind, connected, !entry.spaces.is_empty())
        });
    }

    /// Adds a row for every saved host that has none and is not shown by
    /// another route.
    pub(crate) fn add_saved(&self, hosts: &mut Vec<HostEntry>, saved: &[String]) {
        for host in saved {
            if !self.covers(host) && !hosts.iter().any(|entry| entry.host == *host) {
                hosts.push(HostEntry::new(
                    host,
                    HerdrKind::Herdr1,
                    HostLink::Offline(OfflineReason::NotConnected),
                ));
            }
        }
    }

    /// The hosts without a row that `lead` stands for; `drawn` says which
    /// hosts have one.
    pub(crate) fn behind<'a>(
        &'a self,
        lead: &'a str,
        drawn: impl Fn(&str) -> bool + 'a,
    ) -> impl Iterator<Item = &'a str> {
        let mut seen = std::collections::BTreeSet::new();
        self.0
            .iter()
            .filter(move |fold| fold.lead == lead && !drawn(&fold.host))
            .map(|fold| fold.host.as_str())
            .filter(move |host| seen.insert(*host))
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "same_host_tests.rs"]
mod tests;
