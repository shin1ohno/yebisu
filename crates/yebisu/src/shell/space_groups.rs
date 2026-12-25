//! Named, foldable groups of spaces under one host of the sidebar (#1136).
//!
//! A group belongs to this iPad: nothing of it is sent to a host. This file
//! holds the groups and the rules that change them; `identity` says which
//! space a member is after a reconnect or a restart, `rows` places groups in
//! the sidebar list, `store` keeps them on disk, and `view` and `menu` draw
//! them and take the taps.
//!
//! Groups are kept by the host's SSH destination, so another name for the
//! host changes nothing, and a deleted host takes its groups with it. A
//! group whose last space is gone goes too. The 72 pt rail has no room for a
//! name, so it goes on listing every space in the host's order, ungrouped.
use super::sidebar_list::{ListRow, ListSpace};
use sheprd_client::text::safe_text;
use std::{cell::RefCell, collections::BTreeMap, time::Instant};

mod identity;
mod joining;
mod menu;
mod rows;
mod store;
mod view;

use identity::Member;
pub(crate) use joining::created_space;
pub(crate) use rows::ListGroup;
pub(in crate::shell) use rows::indented;

/// The most groups one host may have.
const MAX_GROUPS: usize = 32;
/// The most grouped spaces, over every host.
const MAX_MEMBERS: usize = 256;
/// The most characters a group's name keeps.
const MAX_NAME: usize = 40;
const DEFAULT_NAME: &str = "New group";

const FULL: &str = "This host has the most groups yebisu keeps";
const TOO_MANY: &str = "yebisu groups up to 256 spaces";
const CHANGED: &str = "The space changed; open the menu again";
/// The rename field closes with this when its group is gone.
pub(in crate::shell) const GONE: &str = "This group is gone.";

#[derive(Clone, Debug, PartialEq, Eq)]
struct Group {
    /// This run's number for the group: never reused, and not saved.
    id: u64,
    name: String,
    folded: bool,
    members: Vec<Member>,
}

/// Every host's groups, by SSH destination, in the order they were made.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Book {
    hosts: BTreeMap<String, Vec<Group>>,
    next_id: u64,
    /// Each host whose daemon restarted while older members are still looked
    /// for: its boot, and until when (`identity`). Not saved.
    restoring: BTreeMap<String, (String, Instant)>,
    /// Counts the changes; `store` writes when it moved.
    revision: u64,
}

/// `text` as a group's name: one line, bounded, `None` when nothing is left.
fn clean_name(text: &str) -> Option<String> {
    let name = safe_text(&super::rename::normalize::normalize_name(text), MAX_NAME);
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

impl Book {
    fn groups(&self, host: &str) -> &[Group] {
        self.hosts.get(host).map_or(&[], Vec::as_slice)
    }

    fn group(&self, id: u64) -> Option<&Group> {
        self.hosts.values().flatten().find(|group| group.id == id)
    }

    fn change(&mut self, id: u64, change: impl FnOnce(&mut Group)) {
        if let Some(group) = self.hosts.values_mut().flatten().find(|g| g.id == id) {
            change(group);
            self.revision += 1;
        }
    }

    /// The group that holds the drawn space `row`.
    fn group_of(&self, row: &ListSpace) -> Option<u64> {
        self.groups(&row.host)
            .iter()
            .find(|group| group.members.iter().any(|m| m.is_row(row)))
            .map(|group| group.id)
    }

    /// Takes `member` out of every group of `host`.
    fn remove(&mut self, host: &str, member: &Member) {
        let Some(groups) = self.hosts.get_mut(host) else {
            return;
        };
        let mut removed = false;
        for group in groups.iter_mut() {
            let before = group.members.len();
            group.members.retain(|m| !m.same_space(member));
            removed |= group.members.len() != before;
        }
        self.revision += u64::from(removed);
        self.drop_empty(host);
    }

    fn drop_empty(&mut self, host: &str) {
        if let Some(groups) = self.hosts.get_mut(host) {
            groups.retain(|group| !group.members.is_empty());
            if groups.is_empty() {
                self.hosts.remove(host);
            }
        }
    }

    fn members(&self) -> usize {
        self.hosts.values().flatten().map(|g| g.members.len()).sum()
    }

    /// Puts `member` in the group `id` of `host`, out of any other.
    fn move_to(&mut self, host: &str, id: u64, member: Member) -> Result<(), &'static str> {
        let Some(group) = self.groups(host).iter().find(|group| group.id == id) else {
            return Err(GONE);
        };
        if group.members.iter().any(|m| m.same_space(&member)) {
            return Ok(());
        }
        let held = self.groups(host).iter().flat_map(|group| &group.members);
        let moves = held.into_iter().any(|m| m.same_space(&member));
        if !moves && self.members() >= MAX_MEMBERS {
            return Err(TOO_MANY);
        }
        self.remove(host, &member);
        self.change(id, |group| group.members.push(member));
        Ok(())
    }

    /// A new, open group of `host` holding `member`.
    fn create(&mut self, host: &str, member: Member) -> Result<u64, &'static str> {
        if host.len() > identity::MAX_TEXT {
            return Err(CHANGED);
        }
        // The space's own group goes when it was its only member.
        let mut next = self.clone();
        next.remove(host, &member);
        if next.groups(host).len() >= MAX_GROUPS {
            return Err(FULL);
        }
        if next.members() >= MAX_MEMBERS {
            return Err(TOO_MANY);
        }
        let taken = |name: &str| next.groups(host).iter().any(|group| group.name == name);
        let name = std::iter::once(DEFAULT_NAME.to_owned())
            .chain((2..).map(|n| format!("{DEFAULT_NAME} {n}")))
            .find(|name| !taken(name))
            .unwrap_or_else(|| DEFAULT_NAME.to_owned());
        next.next_id += 1;
        let id = next.next_id;
        next.hosts.entry(host.to_owned()).or_default().push(Group {
            id,
            name,
            folded: false,
            members: vec![member],
        });
        next.revision += 1;
        *self = next;
        Ok(id)
    }

    /// Ungroup: the group goes, its spaces stay.
    fn dissolve(&mut self, id: u64) {
        for groups in self.hosts.values_mut() {
            let before = groups.len();
            groups.retain(|group| group.id != id);
            self.revision += u64::from(groups.len() != before);
        }
        self.hosts.retain(|_, groups| !groups.is_empty());
    }

    fn rename(&mut self, id: u64, text: &str) {
        if let Some(name) = clean_name(text)
            && self.group(id).is_some_and(|group| group.name != name)
        {
            self.change(id, |group| group.name = name);
        }
    }

    fn forget_host(&mut self, host: &str) {
        self.restoring.remove(host);
        self.revision += u64::from(self.hosts.remove(host).is_some());
    }
}

/// The sidebar's groups and what is open on them.
#[derive(Debug, Default)]
pub(crate) struct SpaceGroups {
    /// In a cell because reader updates settle members through `&self`
    /// (`sidebar::model::record_live`); nothing re-enters it.
    book: RefCell<Book>,
    store: store::Store,
    /// Hosts deleted before the saved groups were read: theirs go then.
    forgotten: Vec<String>,
    /// The group folded by hand around the current space, and that space:
    /// only its row stays until the person goes elsewhere.
    tucked: Option<(u64, String)>,
    /// The space rows of the last drawn list, also those a filter left out.
    drawn: Vec<ListSpace>,
    /// The row a long press is on, and the space it was then.
    pressed: Option<(ListSpace, Member)>,
    menu: Option<menu::GroupMenu>,
    joining: Option<joining::Joining>,
    /// Counts the uses of "+" (`joining`).
    tickets: u64,
}

impl SpaceGroups {
    pub(in crate::shell) fn name(&self, id: u64) -> Option<String> {
        self.book.borrow().group(id).map(|group| group.name.clone())
    }

    /// A deleted saved host: its groups go, also those not loaded yet.
    pub(in crate::shell) fn forget_host(&mut self, host: &str) {
        self.book.get_mut().forget_host(host);
        if !self.store.editable() {
            self.forgotten.push(host.to_owned());
        }
        self.close_menu();
    }

    pub(in crate::shell) fn close_menu(&mut self) {
        self.menu = None;
        self.pressed = None;
    }

    /// The list to draw: `rows` with each host's groups before its other
    /// spaces. A filter, whose `rows` are part of `whole`, opens every
    /// group, so no match is hidden.
    fn arrange(&mut self, rows: Vec<ListRow>, whole: Option<Vec<ListRow>>) -> Vec<ListRow> {
        let filtered = whole.is_some();
        self.drawn = whole
            .as_ref()
            .unwrap_or(&rows)
            .iter()
            .filter_map(|row| match row {
                ListRow::Space(space) => Some(space.clone()),
                _ => None,
            })
            .collect();
        let book = self.book.get_mut();
        let current = self.drawn.iter().find(|row| row.entry.current);
        let now = current.and_then(|row| Some((book.group_of(row)?, row.entry.id.clone())));
        if self.tucked != now {
            self.tucked = None;
        }
        let tucked = self.tucked.as_ref().map(|(id, _)| *id);
        rows::arrange(rows, book, tucked, filtered)
    }

    /// The spaces of `rows` that `arrange` draws, in its order.
    pub(in crate::shell) fn drawn_order(&self, rows: Vec<ListRow>) -> Vec<ListSpace> {
        let tucked = self.tucked.as_ref().map(|(id, _)| *id);
        rows::arrange(rows, &self.book.borrow(), tucked, false)
            .into_iter()
            .filter_map(|row| match row {
                ListRow::Space(space) => Some(space),
                _ => None,
            })
            .collect()
    }

    /// A tap on a group's row that was drawn `open`. Folding the group of
    /// the current space leaves that one row.
    fn toggle(&mut self, id: u64, open: bool) {
        let book = self.book.get_mut();
        self.tucked = None;
        if open {
            let current = self.drawn.iter().find(|row| row.entry.current);
            self.tucked = current
                .filter(|row| book.group_of(row) == Some(id))
                .map(|row| (id, row.entry.id.clone()));
        }
        if book.group(id).is_some_and(|group| group.folded != open) {
            book.change(id, |group| group.folded = open);
        }
    }
}

#[cfg(test)]
#[path = "space_groups_tests.rs"]
pub(in crate::shell) mod tests;
