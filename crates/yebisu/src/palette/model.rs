//! Search ordering for catalog-backed palette rows.
use crate::actions::{Action, availability::UnavailableReason};
use sheprd_commands::Command;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum BrowseRow {
    Command(usize),
    MissingTabs { members: Vec<usize>, count: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Command(Command),
    MissingTabs(u8),
    /// The telnet tab the typed text names (`telnet.rs`).
    Telnet,
    /// The mod at this place of `Smoke::mod_entries`.
    Panel(usize),
    /// A link on the screen, by its place in the session's list.
    Link(u16),
    /// The folder of the focused terminal (`host_files.rs`).
    Files,
}

/// A mod's panel in the palette: it opens or closes like a command.
pub(crate) struct Panel {
    pub(super) id: String,
    pub(crate) label: String,
}

/// The panels that match `query`, or all without one.
pub(super) fn panels(panels: &[Panel], query: &str) -> Vec<usize> {
    let query = query.trim().to_lowercase();
    let mut found: Vec<_> = panels
        .iter()
        .enumerate()
        .map(|(index, panel)| (index, score(&panel.label, &query)))
        .filter(|(_, score)| *score > 0)
        .collect();
    // The best first; the sort keeps the order of the others.
    found.sort_by(|(_, a), (_, b)| b.cmp(a));
    found.into_iter().map(|(index, _)| index).collect()
}

fn browse_order(command: Command) -> Option<(u8, u8)> {
    use Command::*;
    Some(match command {
        Tab => (0, 0),
        CloseTab => (0, 1),
        NextTab => (0, 2),
        PreviousTab => (0, 3),
        RenameTab => (0, 4),
        MoveTabPrevious => (0, 5),
        MoveTabNext => (0, 6),
        ReopenClosedTab => (0, 7),
        Back => (0, 8),
        Forward => (0, 9),
        TabNumber(n @ 1..=9) => (0, 9 + n),
        SplitRight => (1, 0),
        SplitDown => (1, 1),
        ClosePane => (1, 2),
        NextPane => (1, 3),
        PreviousPane => (1, 4),
        FocusLeft => (1, 5),
        FocusRight => (1, 6),
        FocusUp => (1, 7),
        FocusDown => (1, 8),
        Zoom => (1, 9),
        RenamePane => (1, 10),
        ResizeMode => (1, 11),
        ResizeLeft => (1, 12),
        ResizeRight => (1, 13),
        ResizeUp => (1, 14),
        ResizeDown => (1, 15),
        Workspace => (2, 0),
        NewWorktree => (2, 1),
        RenameWorkspace => (2, 2),
        Find => (2, 3),
        CopyMode => (2, 4),
        ToggleSidebar => (2, 5),
        IncreaseFontSize => (2, 6),
        DecreaseFontSize => (2, 7),
        ResetFontSize => (2, 8),
        _ => return None,
    })
}

pub(super) fn browse(rows: &[Action]) -> Vec<(u8, BrowseRow)> {
    let mut ordered: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| browse_order(row.info.command).map(|order| (order, index)))
        .collect();
    ordered.sort_by_key(|(order, _)| *order);
    let mut result = Vec::new();
    let mut cursor = 0;
    while cursor < ordered.len() {
        let ((group, _), index) = ordered[cursor];
        if let Some(UnavailableReason::MissingTab { number, count }) =
            rows[index].unavailable_reason.as_ref()
        {
            let mut members = Vec::new();
            let start = cursor;
            while cursor < ordered.len() {
                let (_, candidate) = ordered[cursor];
                let Some(UnavailableReason::MissingTab {
                    number: next,
                    count: next_count,
                }) = rows[candidate].unavailable_reason.as_ref()
                else {
                    break;
                };
                if usize::from(*next) != usize::from(*number) + cursor - start
                    || next_count != count
                {
                    break;
                }
                members.push(candidate);
                cursor += 1;
            }
            if usize::from(*number) + members.len() == 10 {
                result.push((
                    group,
                    BrowseRow::MissingTabs {
                        members,
                        count: *count,
                    },
                ));
                continue;
            }
            cursor = start;
        }
        result.push((group, BrowseRow::Command(index)));
        cursor += 1;
    }
    result
}

/// The footer counts the unfiltered command catalog, excluding the palette itself.
pub(super) fn counts(rows: &[Action]) -> (usize, usize) {
    let commands = rows
        .iter()
        .filter(|row| row.info.command != Command::Palette);
    let total = commands.clone().count();
    let available = commands.filter(|row| row.available).count();
    (available, total)
}

/// Whether `label` has every word of `query`, given in lower case.
pub(super) fn matches_words(label: &str, query: &str) -> bool {
    score(label, query) > 0
}

fn score(label: &str, query: &str) -> u8 {
    let label = label.to_lowercase();
    if label.starts_with(query) {
        return 3;
    }
    let words: Vec<_> = label
        .split(|c: char| !c.is_alphanumeric())
        .filter(|word| !word.is_empty())
        .collect();
    let tokens: Vec<_> = query.split_whitespace().collect();
    if tokens
        .iter()
        .all(|token| words.iter().any(|word| word.starts_with(token)))
    {
        2
    } else if tokens.iter().all(|token| label.contains(token)) {
        1
    } else {
        0
    }
}

pub(super) fn rank_matches(rows: &[Action], query: &str) -> Vec<usize> {
    let normalized = query.trim().to_lowercase();
    if normalized.is_empty() {
        return Vec::new();
    }
    let mut matches: Vec<_> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| {
            if row.info.command == Command::Palette {
                return None;
            }
            let score = score(&row.label, &normalized);
            (score > 0).then_some((index, score, row.available))
        })
        .collect();
    matches
        .sort_by_key(|(index, score, available)| (std::cmp::Reverse(*score), !available, *index));
    matches.into_iter().map(|(index, _, _)| index).collect()
}
