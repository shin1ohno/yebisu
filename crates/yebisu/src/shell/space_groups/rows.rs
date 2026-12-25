//! Groups in the sidebar list (#1136): pure rows, drawn by `view`.
use super::{Book, Group};
use crate::shell::{
    sidebar_list::{ListRow, ListSpace},
    sidebar_status::SidebarStatus,
    style::metric,
};
use gpui::{AnyElement, div, prelude::*, px};

/// A group's row. The `shown` space rows after it are its members.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ListGroup {
    pub(crate) id: u64,
    /// The host's destination.
    pub(crate) host: String,
    pub(crate) name: String,
    /// The members the host has now, listed or folded away.
    pub(crate) spaces: usize,
    pub(crate) shown: usize,
    pub(crate) open: bool,
    /// The most urgent status of its members.
    pub(crate) dot: SidebarStatus,
    /// The members' tags, while a folded group hides them.
    pub(crate) tags: Vec<&'static str>,
}

/// `rows` with each host's groups after its forwards and before its other
/// spaces. Spaces keep the host's order, in a group and outside. A folded
/// group opens while it holds the current space; `tucked`, the one the
/// person folded around it, keeps that single row.
pub(super) fn arrange(
    rows: Vec<ListRow>,
    book: &Book,
    tucked: Option<u64>,
    open_all: bool,
) -> Vec<ListRow> {
    let mut out = Vec::with_capacity(rows.len());
    let mut spaces = Vec::new();
    let mut groups: &[Group] = &[];
    for row in rows {
        match row {
            ListRow::Space(space) => spaces.push(space),
            ListRow::Host(host) => {
                place(
                    &mut out,
                    groups,
                    std::mem::take(&mut spaces),
                    tucked,
                    open_all,
                );
                groups = book.groups(host.name.destination());
                out.push(ListRow::Host(host));
            }
            // Terminals on other machines stand after the host's spaces.
            ListRow::Machine(row) => {
                let spaces = std::mem::take(&mut spaces);
                place(&mut out, groups, spaces, tucked, open_all);
                groups = &[];
                out.push(ListRow::Machine(row));
            }
            row => out.push(row),
        }
    }
    place(&mut out, groups, spaces, tucked, open_all);
    out
}

fn place(
    out: &mut Vec<ListRow>,
    groups: &[Group],
    mut spaces: Vec<ListSpace>,
    tucked: Option<u64>,
    open_all: bool,
) {
    for group in groups {
        let (members, rest): (Vec<_>, Vec<_>) = spaces
            .into_iter()
            .partition(|space| group.members.iter().any(|m| m.is_row(space)));
        spaces = rest;
        let Some(first) = members.first() else {
            continue;
        };
        let current = members.iter().any(|space| space.entry.current);
        let open = open_all || !group.folded || (current && tucked != Some(group.id));
        let mut row = ListGroup {
            id: group.id,
            host: first.host.clone(),
            name: group.name.clone(),
            spaces: members.len(),
            shown: 0,
            open,
            dot: members
                .iter()
                .map(|space| space.entry.dot)
                .min_by_key(|dot| dot.rank())
                .unwrap_or(SidebarStatus::NoStatus),
            tags: Vec::new(),
        };
        if !open {
            for tag in [SidebarStatus::NeedsYou, SidebarStatus::Error].map(SidebarStatus::label) {
                if members
                    .iter()
                    .any(|space| space.entry.tags().contains(&tag))
                {
                    row.tags.push(tag);
                }
            }
        }
        let shown = members
            .into_iter()
            .filter(|space| open || space.entry.current)
            .map(ListRow::Space)
            .collect::<Vec<_>>();
        row.shown = shown.len();
        out.push(ListRow::Group(row));
        out.extend(shown);
    }
    out.extend(spaces.into_iter().map(ListRow::Space));
}

/// A drawn space row, set in while `inside` counts a group's members.
pub(in crate::shell) fn indented(inside: &mut usize, row: AnyElement) -> AnyElement {
    if *inside == 0 {
        return row;
    }
    *inside -= 1;
    div()
        .flex_none()
        .pl(px(metric::DETAIL_INDENT))
        .child(row)
        .into_any_element()
}
