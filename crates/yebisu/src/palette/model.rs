//! Search ordering for catalog-backed palette rows.
use crate::actions::{Action, availability::UnavailableReason};
use crate::{core::tab_program::Telnet, theme_picker::Palette};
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
    /// A terminal theme, listed while searching (`themes.rs`).
    Theme(Palette),
}

fn browse_order(command: Command) -> Option<(u8, u8)> {
    use Command::*;
    Some(match command {
        Tab => (0, 0),
        CloseTab => (0, 1),
        NextTab => (0, 2),
        PreviousTab => (0, 3),
        RenameTab => (0, 4),
        TabNumber(n @ 1..=9) => (0, 4 + n),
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
        RenameWorkspace => (2, 1),
        Find => (2, 2),
        ToggleSidebar => (2, 3),
        IncreaseFontSize => (2, 4),
        DecreaseFontSize => (2, 5),
        ResetFontSize => (2, 6),
        NextAgent => (2, 7),
        PreviousAgent => (2, 8),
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

/// Other words a person looks for a command by (herdr-app #1163).
fn search_words(command: Command) -> &'static str {
    match command {
        Command::DecreaseFontSize => "smaller font text size",
        Command::Find => "search",
        Command::IncreaseFontSize => "bigger larger font text size",
        Command::ResetFontSize => "font text size",
        Command::ToggleSidebar => "hide show panel hosts spaces agents",
        Command::Workspace | Command::RenameWorkspace => "workspace",
        Command::Zoom => "maximize full screen",
        _ => "",
    }
}

/// How well `query` finds `label`; the label's own words come before the
/// `also` ones, and 0 is no match.
pub(super) fn score(label: &str, also: &str, query: &str) -> u8 {
    let label = label.to_lowercase();
    if label.starts_with(query) {
        return 4;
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
        3
    } else if tokens.iter().all(|token| label.contains(token)) {
        2
    } else if tokens.iter().all(|token| {
        let mut words = words.iter().copied().chain(also.split(' '));
        words.any(|word| word.starts_with(token))
    }) {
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
            let score = score(&row.label, search_words(row.info.command), &normalized);
            (score > 0).then_some((index, score, row.available))
        })
        .collect();
    matches
        .sort_by_key(|(index, score, available)| (std::cmp::Reverse(*score), !available, *index));
    matches.into_iter().map(|(index, _, _)| index).collect()
}

pub(super) fn selections(rows: &[Action], query: &str) -> Vec<Selection> {
    if !query.trim().is_empty() {
        let telnet = Telnet::parse(query).map(|_| Selection::Telnet);
        let commands = rank_matches(rows, query)
            .into_iter()
            .map(|index| Selection::Command(rows[index].info.command));
        return telnet.into_iter().chain(commands).collect();
    }
    browse(rows)
        .into_iter()
        .filter_map(|(_, row)| match row {
            BrowseRow::Command(index) => Some(Selection::Command(rows[index].info.command)),
            BrowseRow::MissingTabs { members, .. } => {
                members
                    .first()
                    .and_then(|index| match rows[*index].info.command {
                        Command::TabNumber(number) => Some(Selection::MissingTabs(number)),
                        _ => None,
                    })
            }
        })
        .collect()
}
