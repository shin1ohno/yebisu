//! Several agents of one tab in the Inbox (herdr-app issue 1345): those that
//! only work or rest fold into one row with a count, and one that waits or
//! has finished unseen always has a row of its own.
use std::collections::BTreeSet;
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
    pub(crate) open: bool,
}

#[derive(Debug, PartialEq)]
pub(crate) enum Entry<'a> {
    Agent(&'a Row),
    Tab(TabRow),
}

/// The Inbox as drawn. A folded tab stands in Working while one of its
/// agents works, else in Idle; open, its agents follow it.
pub(crate) fn entries<'a>(
    sections: &'a [(Group, Vec<Row>)],
    tab: impl Fn(&Row) -> Option<TabKey>,
    open: &BTreeSet<TabKey>,
) -> Vec<(Group, Vec<Entry<'a>>)> {
    let folds = |group| matches!(group, Group::Working | Group::Idle);
    let all = || sections.iter().flat_map(|(_, rows)| rows);
    let inside = |key: &TabKey| {
        let rows = all().filter(|row| tab(row).as_ref() == Some(key));
        rows.collect::<Vec<_>>()
    };
    let folded = |key: &TabKey| inside(key).iter().filter(|r| folds(r.group)).count() >= LEAST;
    let mut drawn = BTreeSet::new();
    let mut result = Vec::new();
    for (group, rows) in sections {
        let mut entries = Vec::new();
        for row in rows {
            let key = tab(row).filter(|key| folds(row.group) && folded(key));
            let Some(key) = key else {
                entries.push(Entry::Agent(row));
                continue;
            };
            if !drawn.insert(key.clone()) {
                continue;
            }
            let open = open.contains(&key);
            let agents = inside(&key);
            entries.push(Entry::Tab(TabRow {
                working: agents.iter().filter(|r| r.group == Group::Working).count(),
                agents: agents.len(),
                key: key.clone(),
                open,
            }));
            if open {
                let agents = agents.into_iter().filter(|row| folds(row.group));
                entries.extend(agents.map(Entry::Agent));
            }
        }
        if !entries.is_empty() {
            result.push((*group, entries));
        }
    }
    result
}
