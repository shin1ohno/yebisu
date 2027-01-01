//! What the report calls a terminal. Each host counts its terminals from n0 on,
//! so two of them often have one name: then the host is said too, and where that
//! is the same as well, when it began.
use super::words::{self, Zone};
use crate::recordings::Night;
use std::collections::BTreeMap;
use yebisu_recall::model::TerminalUid;

/// A name, and what tells it from others like it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Name {
    pub(super) name: String,
    pub(super) more: Option<String>,
}

impl Name {
    /// All of it in one line.
    pub(super) fn whole(self) -> String {
        match self.more {
            Some(more) => format!("{} {more}", self.name),
            None => self.name,
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Names(BTreeMap<TerminalUid, Name>);

impl Names {
    pub(super) fn of(night: &Night, zone: Zone) -> Self {
        let report = &night.joined;
        let mut names: BTreeMap<TerminalUid, Name> = BTreeMap::new();
        let mut twins: BTreeMap<String, Vec<TerminalUid>> = BTreeMap::new();
        let lanes = report.lanes.iter().map(|lane| (lane.uid, &lane.terminal));
        let rows = report.rows.iter().map(|row| (row.uid, &row.terminal));
        for (uid, name) in lanes.chain(rows) {
            names.entry(uid).or_insert_with(|| {
                let name = words::clean(name);
                twins.entry(name.clone()).or_default().push(uid);
                Name { name, more: None }
            });
        }
        for uids in twins.values().filter(|uids| uids.len() > 1) {
            let hosts: Vec<String> = uids.iter().map(|uid| host(night, *uid)).collect();
            let one_host = hosts.iter().all(|host| *host == hosts[0]);
            for (uid, host) in uids.iter().zip(&hosts) {
                let alone = hosts.iter().filter(|other| *other == host).count() == 1;
                let began = (!alone).then(|| began(night, *uid, zone)).flatten();
                let parts = [
                    (!one_host).then(|| format!("on {host}")),
                    began.map(|at| format!("from {at}")),
                ];
                let parts: Vec<String> = parts.into_iter().flatten().collect();
                if let Some(name) = names.get_mut(uid).filter(|_| !parts.is_empty()) {
                    name.more = Some(parts.join(" "));
                }
            }
        }
        Self(names)
    }

    pub(super) fn get(&self, uid: TerminalUid) -> Name {
        self.0.get(&uid).cloned().unwrap_or_else(|| Name {
            name: uid.to_string(),
            more: None,
        })
    }

    /// [`Name::whole`] of a terminal.
    pub(super) fn whole(&self, uid: TerminalUid) -> String {
        self.get(uid).whole()
    }
}

fn host(night: &Night, uid: TerminalUid) -> String {
    let saved = night.host_of(uid).map(|host| words::clean(&host.name));
    let lanes = || night.joined.lanes.iter().find(|lane| lane.uid == uid);
    saved
        .or_else(|| lanes().map(|lane| words::clean(&lane.host)))
        .unwrap_or_default()
}

fn began(night: &Night, uid: TerminalUid, zone: Zone) -> Option<String> {
    let lane = night.joined.lanes.iter().find(|lane| lane.uid == uid);
    let first = lane.and_then(|lane| lane.spans.first()).map(|span| span.1);
    let row = night.joined.rows.iter().find(|row| row.uid == uid);
    first.or(row.map(|row| row.from)).map(|at| zone.clock(at))
}

#[cfg(test)]
#[path = "names_tests.rs"]
mod tests;
