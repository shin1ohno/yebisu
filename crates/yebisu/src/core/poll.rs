//! The discovery poll's snapshots of a host's Herdr 2 spaces: which rows the
//! sidebar lists, which empty spaces are due to be stopped (`vacate.rs`), and
//! which saved layouts belong to a server that is gone.
use super::{
    ExternalObservation, Observations, SessionList, store,
    vacate::{self, Expect, Stopped},
    worker,
};
use sheprd_core_client::wire::Terminal;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    sync::Arc,
    time::Instant,
};

/// What one discovery output says of each space of the host.
struct Snapshot {
    /// A server answered, or none is there (`None`: no socket, or nothing
    /// listens); both are rows of the sidebar.
    observed: Observations,
    /// Spaces whose server may be there but did not answer in time (or the
    /// row was unreadable): nothing is known of them.
    unknown: BTreeSet<String>,
    /// The names-only listing (no python3 on the host): it cannot say whether
    /// a listed space's server answers.
    names_only: bool,
    /// The whole list was read. Else a space that is not in it is unknown:
    /// its row was cut off, or no line of it could be read.
    complete: bool,
}

pub(super) fn record_discovery(
    lists: &SessionList,
    root: Option<&Path>,
    host: &str,
    output: Option<&[u8]>,
) -> crate::Result<bool> {
    record_discovery_at(lists, root, host, output, Instant::now())
}

/// Takes what agents that quit left behind out of the answers.
fn clean_reports(lists: &SessionList, observed: &mut Observations, unknown: &BTreeSet<String>) {
    let mut lists = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let reports = &mut lists.discovery.reports;
    reports.retain(|name, _| unknown.contains(name) || matches!(observed.get(name), Some(Some(_))));
    for (name, row) in observed {
        let Some(row) = row else {
            continue;
        };
        let (core, reports) = reports.entry(name.clone()).or_default();
        if *core != row.core_id {
            *core = row.core_id.clone();
            *reports = Default::default();
        }
        reports.clean(&mut row.terminals);
    }
}

/// Takes one snapshot at `now`. `output` is `None` when the poll failed
/// (transport error or timeout): then nothing is deleted or forgotten. The
/// spaces found vacant are noted in `Discovery::vacancies`; `due_vacancies`
/// names those that stayed so long enough to be stopped.
pub(super) fn record_discovery_at(
    lists: &SessionList,
    root: Option<&Path>,
    host: &str,
    output: Option<&[u8]>,
    now: Instant,
) -> crate::Result<bool> {
    let Some(snapshot) = output.map(parse_discovery) else {
        return Ok(record_failure(lists));
    };
    let Snapshot {
        mut observed,
        mut unknown,
        names_only,
        complete,
    } = snapshot;
    // What the list did not get to say anything of keeps its row and file.
    let mut unread = BTreeMap::new();
    if !complete {
        unread = unread_rows(lists, |name| {
            observed.contains_key(name) || unknown.contains(name)
        });
        unknown.extend(unread.keys().cloned());
        let saved = store::sessions(root, host)?.into_iter();
        unknown.extend(saved.filter(|name| !observed.contains_key(name)));
    }
    clean_reports(lists, &mut observed, &unknown);
    // Spaces holding a terminal whose state is not finished: never vacant,
    // whatever the saved tabs say (a state this client does not know counts).
    let busy = observed
        .iter()
        .filter(|(_, row)| {
            row.as_ref()
                .is_some_and(|row| !vacate::vacant(0, &row.terminals))
        })
        .map(|(name, _)| name.clone())
        .collect::<BTreeSet<_>>();
    let pids = observed
        .iter()
        .filter_map(|(name, row)| Some((name.clone(), row.as_ref()?.pid)))
        .collect::<BTreeMap<_, _>>();
    // The answering spaces, for Close Space (#249 B).
    let answering = observed
        .iter()
        .filter_map(|(name, row)| {
            let row = row.as_ref()?;
            Some((
                name.clone(),
                row.core_id.clone(),
                row.pid,
                row.terminals.clone(),
            ))
        })
        .collect::<Vec<_>>();
    let mut facts = observed
        .iter()
        .filter_map(|(name, row)| {
            let row = row.as_ref()?;
            let facts = super::kin::facts(&row.terminals, (&row.core_id, ""));
            Some((name.clone(), facts))
        })
        .collect::<BTreeMap<_, _>>();
    let (pinned, muted) = observed
        .iter()
        .filter_map(|(name, row)| {
            use super::agent_labels::{muted, pinned};
            let terminals = &row.as_ref()?.terminals;
            Some((
                (name.clone(), pinned(terminals)),
                (name.clone(), muted(terminals)),
            ))
        })
        .unzip::<_, _, BTreeMap<_, _>, BTreeMap<_, _>>();
    let listed = observed
        .keys()
        .cloned()
        .chain(unknown.iter().cloned())
        .collect::<BTreeSet<_>>();
    // A space whose server did not answer is still a (unconfirmed) row.
    for name in &unknown {
        observed.entry(name.clone()).or_insert(None);
    }
    let rows = worker::catalog_sessions(root, host, observed)?;
    let mut guard = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let current = guard.current.clone();
    let discovery = &mut guard.discovery;
    discovery.failed = false;
    super::named_close::observe_listed(&mut discovery.listed, now, answering);
    let mut rows = rows;
    for row in &mut rows {
        if let Some(last) = unread.remove(&row.name) {
            *row = last;
        }
    }
    // A space stopped here stays off the rows while its server does not
    // answer, or answers as the one that was stopped (a poll that began before
    // the stop). It comes back when another client starts it again and it
    // runs a terminal: a different pid, or (pid not known) a live terminal.
    discovery.removed.retain(|name, stopped_pid| {
        let answering = pids.contains_key(name);
        let restarted = match stopped_pid {
            Some(pid) => pids
                .get(name)
                .is_some_and(|now| now.is_some_and(|n| n != *pid)),
            None => busy.contains(name),
        };
        (listed.contains(name) || !complete) && !(answering && restarted)
    });
    rows.retain(|row| !discovery.removed.contains_key(&row.name));
    // A saved layout whose server this successful poll does not find is a
    // space that is gone (stopped elsewhere, or by `hc server stop`): it
    // leaves the sidebar and its layout file is deleted. Only "absent" counts:
    // no socket, or nothing listening, in two successful polls in a row. A
    // server that did not answer in time (`unknown`) is neither: its row and
    // file stay.
    //
    // A space with no saved layout whose server is absent is only the state
    // directory a stopped server leaves (`discover.py` lists every one): it
    // is no row from the first poll, as there is no file to wait before
    // deleting (#280). It comes back once a server answers there.
    let saved = store::sessions(root, host)?
        .into_iter()
        .collect::<BTreeSet<_>>();
    let mut gone = Vec::new();
    let mut leftover = BTreeSet::new();
    let mut absent = BTreeSet::new();
    for row in rows
        .iter()
        .filter(|row| !row.confirmed && row.name != current && !vacate::protected(&row.name))
    {
        if !listed.contains(&row.name) {
            gone.push(row.name.clone());
        } else if !names_only && !unknown.contains(&row.name) {
            if !saved.contains(&row.name) {
                leftover.insert(row.name.clone());
            } else if discovery.unanswered.contains(&row.name) {
                gone.push(row.name.clone());
            }
            absent.insert(row.name.clone());
        }
    }
    discovery.unanswered = absent;
    rows.retain(|row| !gone.contains(&row.name) && !leftover.contains(&row.name));
    let vacant = rows
        .iter()
        .filter(|row| {
            row.confirmed
                && !vacate::protected(&row.name)
                && !busy.contains(&row.name)
                && row.tabs.is_empty()
        })
        .filter_map(|row| {
            let id = row.core_id.clone()?;
            Some((
                row.name.clone(),
                Expect::seen(id, pids.get(&row.name).copied().flatten()),
            ))
        })
        .collect();
    discovery.vacancies.observe(now, vacant);
    let core = |rows: &[super::SessionInfo], name: &str| {
        let row = rows.iter().find(|row| row.name == name);
        row.and_then(|row| row.core_id.clone())
    };
    let listed_before = discovery.rows.as_deref().unwrap_or_default();
    for (name, next) in &mut facts {
        // Another core has other terminals at the same addresses.
        if let Some(before) = discovery.facts.get(name)
            && core(listed_before, name) == core(&rows, name)
        {
            super::kin::adopt(before, next);
        }
    }
    let facts = facts
        .into_iter()
        .map(|(name, facts)| (name, Arc::new(facts)))
        .collect::<super::kin::SessionFacts>();
    let repinned = discovery.pinned != pinned;
    discovery.pinned = pinned;
    discovery.muted = muted;
    let changed = discovery.rows.as_ref() != Some(&rows) || discovery.facts != facts;
    if changed {
        discovery.rows = Some(rows);
        discovery.facts = facts;
    }
    drop(guard);
    if !gone.is_empty() {
        let _storage = store::LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        for name in &gone {
            if let Err(error) = store::remove_workspace(root, host, name) {
                tracing::warn!(%error, %name, "Forget a Herdr 2 space that is gone");
            }
        }
    }
    Ok(changed || repinned || !gone.is_empty())
}

/// The last rows of the spaces `read` does not know, unconfirmed: a list cut
/// short says nothing of them.
fn unread_rows(
    lists: &SessionList,
    read: impl Fn(&str) -> bool,
) -> BTreeMap<String, super::SessionInfo> {
    let lists = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let rows = lists.discovery.rows.iter().flatten();
    rows.filter(|row| !read(&row.name))
        .map(|row| {
            let mut row = row.clone();
            row.mark_unconfirmed();
            (row.name.clone(), row)
        })
        .collect()
}

/// A failed poll (transport error or timeout) deletes nothing and forgets
/// nothing: rows and layouts stay. Two in a row mark every row unconfirmed.
fn record_failure(lists: &SessionList) -> bool {
    let mut lists = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let discovery = &mut lists.discovery;
    discovery.unanswered.clear();
    // A single transport failure leaves the last snapshot usable.
    if !std::mem::replace(&mut discovery.failed, true) {
        return false;
    }
    // Nothing is known of any space now: none closes from the menu.
    discovery.listed.clear();
    discovery.pinned.clear();
    discovery.muted.clear();
    let Some(rows) = &mut discovery.rows else {
        return false;
    };
    let mut changed = false;
    for row in rows.iter_mut().filter(|row| row.confirmed) {
        row.mark_unconfirmed();
        changed = true;
    }
    changed
}

/// The spaces (name, server) the polls found vacant at two snapshots at least
/// `vacate::GRACE` apart, other than `current`, which its own worker removes.
pub(super) fn due_vacancies(
    lists: &SessionList,
    now: Instant,
    current: &str,
) -> Vec<(String, Expect)> {
    let lists = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    lists
        .discovery
        .vacancies
        .due(now)
        .into_iter()
        .filter(|(name, _)| name != current)
        .collect()
}

/// Stops one vacant space found by a poll and forgets it: its saved layout,
/// its row, its timer. The stop itself checks, on the host, that the server is
/// the one seen and that no terminal runs in it, so a terminal started since
/// the snapshot keeps the space (`Stopped::Busy`). On a failure the space stays
/// listed, the error is the result, and it is kept as the notice the screen
/// shows (`SessionLists::notice`). Blocking: a worker thread only.
pub(super) fn retire_vacant(
    lists: &SessionList,
    root: Option<&Path>,
    host: &str,
    (name, expect): &(String, Expect),
    stop: &vacate::Stopper,
) -> crate::Result<Stopped> {
    let stopped = match stop(name, expect) {
        Ok(stopped) => stopped,
        Err(error) => {
            let mut lists = lists
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            lists.discovery.vacancies.failed(name, expect);
            lists.notice = Some(format!("Could not remove Herdr 2 space {name}: {error}"));
            return Err(error);
        }
    };
    let mut guard = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    guard.discovery.vacancies.done(name);
    if stopped == Stopped::Busy {
        return Ok(stopped);
    }
    drop(guard);
    {
        let _storage = store::LOCK
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if let Err(error) = store::remove_workspace(root, host, name) {
            tracing::warn!(%error, %name, "Forget a removed Herdr 2 space");
        }
    }
    let mut lists = lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    lists.discovery.removed.insert(name.clone(), expect.pid);
    if let Some(rows) = &mut lists.discovery.rows {
        rows.retain(|row| &row.name != name);
    }
    // Its failure, if one was shown, is over with the space.
    if lists
        .notice
        .as_ref()
        .is_some_and(|notice| notice.contains(&format!("space {name}:")))
    {
        lists.notice = None;
    }
    Ok(stopped)
}

#[cfg(any(target_os = "ios", test))]
/// [`listed_spaces`] for a caller that takes a space missing from it as gone:
/// an error when the list was cut short and does not name `wanted`, or, with
/// none wanted, names nothing.
pub(super) fn find_spaces(output: &[u8], wanted: Option<&str>) -> crate::Result<BTreeSet<String>> {
    let names = listed_spaces(output);
    let found = wanted.map_or(!names.is_empty(), |wanted| names.contains(wanted));
    if found || parse_discovery(output).complete {
        return Ok(names);
    }
    Err(crate::Error::Ssh(
        "the host's list of Herdr 2 spaces was cut short".into(),
    ))
}

#[cfg(any(target_os = "ios", test))]
/// Every space a discovery output names, whatever its server's state: a
/// space is gone only when its host no longer lists it.
pub(super) fn listed_spaces(output: &[u8]) -> BTreeSet<String> {
    let Snapshot {
        observed, unknown, ..
    } = parse_discovery(output);
    observed.into_keys().chain(unknown).collect()
}

#[cfg(any(target_os = "ios", test))]
/// The spaces whose server answered the discovery output's query: a row
/// with no server, or one that did not answer, is not one of them, and
/// neither is any name of a host without python3 (names only).
pub(super) fn running_spaces(output: &[u8]) -> BTreeSet<String> {
    parse_discovery(output)
        .observed
        .into_iter()
        .filter_map(|(name, server)| server.map(|_| name))
        .collect()
}

fn parse_discovery(output: &[u8]) -> Snapshot {
    let valid = |name: &str| {
        !name.is_empty()
            && name.trim() == name
            && !name.chars().any(char::is_control)
            && sheprd_client::core_connect_command(name).is_ok()
    };
    // A login shell's greeting may come before either list; no row has a NUL.
    if let Some(start) = output.iter().position(|byte| *byte == 0) {
        let names = &output[start + 1..];
        return Snapshot {
            observed: names
                .split(|byte| *byte == 0)
                .filter_map(|field| std::str::from_utf8(field).ok())
                .filter(|name| valid(name))
                .map(|name| (name.to_owned(), None))
                .collect(),
            unknown: BTreeSet::new(),
            names_only: true,
            // The list ends with an empty name.
            complete: names == b"\0" || names.ends_with(b"\0\0"),
        };
    }
    let mut observed = Observations::new();
    let mut unknown = BTreeSet::new();
    // `discover.py` starts its list with the line `"begin"` and ends a whole one
    // with `"end"`, one it had to cut with `"cut"`. Any line between them that
    // is no row may stand for one.
    let mut unreadable = false;
    let mut ended = false;
    for line in output.split(|byte| *byte == b'\n') {
        if line.is_empty() {
            continue;
        }
        if line == b"\"begin\"" {
            // What a startup file printed before the list is no part of it.
            unreadable = false;
            observed.clear();
            unknown.clear();
            continue;
        }
        ended = line == b"\"end\"";
        let Ok(serde_json::Value::Array(row)) = serde_json::from_slice(line) else {
            unreadable |= !ended;
            continue;
        };
        let Some(name) = row.first().and_then(serde_json::Value::as_str) else {
            unreadable = true;
            continue;
        };
        if !valid(name) {
            continue;
        }
        match row.get(1) {
            // No socket, or nothing listens: the server is absent.
            Some(serde_json::Value::Null) => {
                observed.insert(name.to_owned(), None);
            }
            Some(serde_json::Value::Array(server)) => match observation(server) {
                Some(server) => {
                    observed.insert(name.to_owned(), Some(server));
                }
                None => {
                    unknown.insert(name.to_owned());
                }
            },
            // "unknown", or a row this client cannot read.
            _ => {
                unknown.insert(name.to_owned());
            }
        }
    }
    Snapshot {
        observed,
        unknown,
        names_only: false,
        complete: ended && !unreadable,
    }
}

/// `[core id, terminals, pid?]`.
fn observation(server: &[serde_json::Value]) -> Option<ExternalObservation> {
    let core_id = server.first()?.as_str().filter(|id| !id.is_empty())?;
    let terminals = serde_json::from_value::<Vec<Terminal>>(server.get(1)?.clone()).ok()?;
    Some(ExternalObservation {
        core_id: core_id.to_owned(),
        terminals,
        pid: server.get(2).and_then(serde_json::Value::as_u64),
    })
}

/// A row of the host's spaces, for tests that read the discovery rows.
#[cfg(test)]
pub(super) fn listed_rows(lists: &SessionList) -> Vec<super::SessionInfo> {
    lists
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .discovery
        .rows
        .clone()
        .unwrap_or_default()
}
