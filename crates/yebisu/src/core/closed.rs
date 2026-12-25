//! The tabs and panes closed on this iPad, newest last, for Reopen
//! (herdr-app #1243). Kept while the app runs, for each host's session, so
//! a lost link or a visit to another host forgets nothing; never saved. A
//! terminal that ended by itself is not here: only Close is a mistake to
//! take back.
use super::store::Saved;
use sheprd_backend::TerminalId;
use std::{
    collections::{BTreeMap, VecDeque},
    sync::{Mutex, MutexGuard, PoisonError},
};

/// The most kept for one session; the oldest goes first.
const MOST: usize = 20;

pub(super) struct Closed {
    /// The herdr-core it ran on. The id is new once that core's state is
    /// wiped, and the terminals' addresses then name others.
    pub(super) core: String,
    /// The document space the tab was in, as id, name and folder; `None`
    /// for a tab only the iPad has.
    pub(super) space: Option<(String, String, String)>,
    pub(super) tab: String,
    pub(super) name: String,
    /// The tab's place among its space's tabs.
    pub(super) index: usize,
    /// The tab's panes before the close.
    pub(super) layout: Saved,
    /// Those that ended, each with the folder it was in.
    pub(super) panes: Vec<(TerminalId, Option<String>)>,
}

type Kept = BTreeMap<(String, String), VecDeque<Closed>>;
static KEPT: Mutex<Kept> = Mutex::new(BTreeMap::new());

fn kept() -> MutexGuard<'static, Kept> {
    KEPT.lock().unwrap_or_else(PoisonError::into_inner)
}

fn key((host, session): (&str, &str)) -> (String, String) {
    (host.to_owned(), session.to_owned())
}

pub(super) fn keep(place: (&str, &str), closed: Closed) {
    let mut kept = kept();
    let list = kept.entry(key(place)).or_default();
    if list.len() == MOST {
        list.pop_front();
    }
    list.push_back(closed);
}

/// The one closed last, which is not kept any more.
pub(super) fn take(place: (&str, &str)) -> Option<Closed> {
    kept().get_mut(&key(place))?.pop_back()
}

/// `core` serves this session now: what closed on another one, whose
/// addresses mean nothing here, cannot come back.
pub(super) fn serve(place: (&str, &str), core: &str) {
    if let Some(list) = kept().get_mut(&key(place)) {
        list.retain(|closed| closed.core == core);
    }
}

/// Whether anything closed on `session` of `host` can come back.
pub(crate) fn any(host: &str, session: &str) -> bool {
    let kept = kept();
    let list = kept.get(&key((host, session)));
    list.is_some_and(|list| !list.is_empty())
}

#[cfg(test)]
#[path = "closed_tests.rs"]
mod tests;
