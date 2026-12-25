//! Several agents of one tab in the Inbox (herdr-app issue 1345): those that
//! only work or rest fold into one row with a count, and one that waits or
//! has finished unseen always has a row of its own.
use std::collections::{BTreeMap, BTreeSet};
use yebisu_parity::inbox::{Group, Row};

/// Fewer agents than this are drawn one by one.
const LEAST: usize = 3;

/// A tab: its list, its space row and its number there.
pub(crate) type TabKey = (String, String, u64);

/// A tab's folded agents.
#[derive(Debug, PartialEq)]
pub(crate) struct TabRow {
    pub(crate) key: TabKey,
    /// Working agents, of all agents the tab has in the Inbox.
    pub(crate) working: usize,
    pub(crate) agents: usize,
    /// Those of them that fold.
    pub(crate) folded: usize,
    pub(crate) open: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Entry<'a> {
    Agent(&'a Row),
    Tab(TabRow),
}

/// How many agents `entries`, one group's, stand for: a folded tab stands
/// for its agents, an open one is followed by them.
pub(crate) fn agents_in(entries: &[Entry<'_>]) -> usize {
    let agents = entries.iter().map(|entry| match entry {
        Entry::Agent(_) => 1,
        Entry::Tab(tab) if tab.open => 0,
        Entry::Tab(tab) => tab.folded,
    });
    agents.sum()
}

/// The Inbox as drawn. A folded tab stands in Working while one of its
/// agents works, else in Idle; open, its agents follow it. It is made at
/// every draw, so `tab` is asked once for each row.
pub(crate) fn entries<'a>(
    sections: &'a [(Group, Vec<Row>)],
    tab: impl Fn(&Row) -> Option<TabKey>,
    open: &BTreeSet<TabKey>,
) -> Vec<(Group, Vec<Entry<'a>>)> {
    let folds = |group| matches!(group, Group::Working | Group::Idle);
    let mut inside = BTreeMap::<TabKey, Vec<&Row>>::new();
    let mut keys = sections
        .iter()
        .flat_map(|(_, rows)| rows)
        .map(|row| {
            let key = tab(row)?;
            inside.entry(key.clone()).or_default().push(row);
            Some(key).filter(|_| folds(row.group))
        })
        .collect::<Vec<_>>()
        .into_iter();
    let mut drawn = BTreeSet::new();
    let mut result = Vec::new();
    for (group, rows) in sections {
        let mut entries = Vec::new();
        for (row, key) in rows.iter().zip(keys.by_ref()) {
            let tab = key.and_then(|key| {
                let agents = inside.get(&key)?;
                let folded = agents.iter().filter(|row| folds(row.group)).count();
                (folded >= LEAST).then_some((key, agents, folded))
            });
            let Some((key, agents, folded)) = tab else {
                entries.push(Entry::Agent(row));
                continue;
            };
            if !drawn.insert(key.clone()) {
                continue;
            }
            let open = open.contains(&key);
            entries.push(Entry::Tab(TabRow {
                working: agents.iter().filter(|r| r.group == Group::Working).count(),
                agents: agents.len(),
                folded,
                key,
                open,
            }));
            if open {
                let agents = agents.iter().filter(|row| folds(row.group));
                entries.extend(agents.map(|row| Entry::Agent(row)));
            }
        }
        if !entries.is_empty() {
            result.push((*group, entries));
        }
    }
    result
}
