//! Helpers listed under the agent that started them.
//!
//! Herdr 2 tells which terminal started which. The sidebar computes its order
//! as before; `arrange` then puts each helper under its parent and moves a
//! family to the group of its most urgent helper. Parents come from hosts, so
//! they can be missing, wrong or in a circle: such a helper is a normal row,
//! and no row is ever lost.
use crate::map::Mark;
use std::collections::BTreeMap;

/// The deepest level a helper is drawn at, and the most parents followed.
pub const MAX_DEPTH: usize = 32;

/// The longest parent address read, in bytes.
const PARENT_BYTES: usize = 512;

/// One live terminal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Member {
    /// The caller's number for one session of one host: parents only count
    /// inside it, because two hosts use the same addresses.
    pub scope: usize,
    /// The terminal's address in its host's list.
    pub address: String,
    /// The address of the terminal that started this one (`normalise_parent`).
    pub parent: Option<String>,
    /// The terminal's own status.
    pub mark: Mark,
}

/// One row to draw.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row {
    /// The terminal's place in the members given to `arrange`.
    pub index: usize,
    /// 0 for a row of its own, 1 for a helper of that row, and so on.
    pub depth: usize,
    /// For each level from 1 to `depth`, if that branch is its parent's last.
    pub last: Vec<bool>,
    /// How many helpers are below this row, folded away or not.
    pub helpers: usize,
    /// The helpers are not in the list because the family is folded.
    pub folded: bool,
    /// The most urgent mark among the helpers; `None` without helpers.
    pub helper_mark: Option<Mark>,
    /// The group the row belongs to: its own mark, lifted by its helpers.
    pub group: Mark,
}

/// A machine the host knows, for `normalise_parent`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct KnownMachine<'a> {
    /// The machine's id.
    pub id: &'a str,
    /// The name addresses use.
    pub name: &'a str,
    /// The name or address it is reached at.
    pub host: &'a str,
}

/// A parent as the host sent it, made equal to the address in its terminal
/// list. `own` is the host's own id and name. `None` for text that cannot be
/// an address. A name that addresses use wins over an id, and an id over a
/// host; a prefix that is not known or is the host of two machines stays.
pub fn normalise_parent(
    parent: &str,
    own: (&str, &str),
    machines: &[KnownMachine<'_>],
) -> Option<String> {
    if parent.trim().is_empty()
        || parent.len() > PARENT_BYTES
        || parent.chars().any(char::is_control)
    {
        return None;
    }
    let Some((prefix, id)) = parent.split_once('/') else {
        return Some(parent.to_owned());
    };
    if prefix.is_empty() || id.is_empty() {
        return None;
    }
    if prefix == own.0 || prefix == own.1 {
        return Some(id.to_owned());
    }
    let named = machines.iter().find(|machine| machine.name == prefix);
    let known = named.or_else(|| machines.iter().find(|machine| machine.id == prefix));
    let machine = known.or_else(|| {
        let mut hosts = machines.iter().filter(|machine| machine.host == prefix);
        match (hosts.next(), hosts.next()) {
            (Some(only), None) => Some(only),
            _ => None,
        }
    });
    Some(match machine {
        Some(machine) if !machine.name.is_empty() => format!("{}/{id}", machine.name),
        _ => parent.to_owned(),
    })
}

/// The mark of a family: `own`, or a more urgent one of a helper. A helper
/// that is done reports to its parent, so it counts as idle.
pub fn urgency(own: Mark, helpers: &[Mark]) -> Mark {
    helpers.iter().copied().map(reported).fold(own, Mark::or)
}

fn reported(helper: Mark) -> Mark {
    match helper {
        Mark::Done => Mark::Idle,
        other => other,
    }
}

/// Each member's parent, found once for a whole list. A caller that asks for
/// many members keeps one of these: `ancestors` and `root` read all members on
/// every call.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parents {
    links: Vec<Option<usize>>,
}

impl Parents {
    /// Finds the parents of all `members`. Links that make a circle are cut.
    pub fn of(members: &[Member]) -> Self {
        Self {
            links: links(members),
        }
    }

    /// The places of the parents of member `index`, the nearest first: at most
    /// `MAX_DEPTH`, and none for a member whose parents run in a circle.
    pub fn above(&self, index: usize) -> impl Iterator<Item = usize> + '_ {
        let parent = |at: usize| self.links.get(at).copied().flatten();
        std::iter::successors(parent(index), move |&at| parent(at)).take(MAX_DEPTH)
    }

    /// The place of the last of `above`, or `index` itself.
    pub fn root(&self, index: usize) -> usize {
        self.above(index).last().unwrap_or(index)
    }
}

/// `Parents::above` for one member.
pub fn ancestors(members: &[Member], index: usize) -> Vec<usize> {
    Parents::of(members).above(index).collect()
}

/// `Parents::root` for one member.
pub fn root(members: &[Member], index: usize) -> usize {
    Parents::of(members).root(index)
}

/// Each member's parent. Links that make a circle are cut.
fn links(members: &[Member]) -> Vec<Option<usize>> {
    let mut places = BTreeMap::new();
    for (index, member) in members.iter().enumerate() {
        places
            .entry((member.scope, member.address.as_str()))
            .or_insert(index);
    }
    let mut links: Vec<Option<usize>> = members
        .iter()
        .map(|member| {
            let parent = member
                .parent
                .as_deref()
                .filter(|parent| !parent.is_empty())?;
            places.get(&(member.scope, parent)).copied()
        })
        .collect();
    // Follow each chain once. `walk` is the chain a member was first met in.
    let mut walks: Vec<Option<usize>> = vec![None; members.len()];
    for start in 0..members.len() {
        let mut at = Some(start);
        while let Some(index) = at {
            match walks[index] {
                None => {
                    walks[index] = Some(start);
                    at = links[index];
                }
                // Met again in the same chain: this member is on a circle.
                Some(walk) if walk == start => {
                    let mut on = links[index].take();
                    while let Some(next) = on {
                        on = links[next].take();
                    }
                    break;
                }
                Some(_) => break,
            }
        }
    }
    links
}

/// Puts helpers under their parents.
///
/// `order` holds places in `members`, in the order the sidebar computed; every
/// one of them gets exactly one row, unless its family is folded. A member not
/// in `order`, such as a plain shell, is only listed below an agent that is. A
/// pinned helper keeps a row of its own. Rows that no helper lifts keep their
/// order; a lifted one goes to the end of the group it is lifted into.
pub fn arrange(
    order: &[usize],
    members: &[Member],
    pinned: &dyn Fn(usize) -> bool,
    folded: &dyn Fn(usize) -> bool,
) -> Vec<Row> {
    let mut place: Vec<Option<usize>> = vec![None; members.len()];
    for (position, &index) in order.iter().enumerate() {
        if let Some(slot) = place.get_mut(index)
            && slot.is_none()
        {
            *slot = Some(position);
        }
    }
    let forest = Forest::new(members, &place, pinned);
    let mut rows = Vec::with_capacity(order.len());
    for top in forest.tops(&place, pinned) {
        let mut pending = vec![(top, Vec::new())];
        while let Some((index, last)) = pending.pop() {
            let kids = &forest.kids[index];
            let is_folded = !kids.is_empty() && folded(index);
            if !is_folded {
                for (nth, &kid) in kids.iter().enumerate().rev() {
                    let mut branch: Vec<bool> = last.clone();
                    branch.push(nth + 1 == kids.len());
                    pending.push((kid, branch));
                }
            }
            rows.push(Row {
                index,
                depth: last.len(),
                last,
                helpers: forest.helpers[index],
                folded: is_folded,
                helper_mark: (!kids.is_empty()).then(|| forest.raw[index]),
                group: forest.group[index],
            });
        }
    }
    rows
}

/// The families as they are drawn.
struct Forest {
    /// The helpers right below each member, in the order they are drawn.
    kids: Vec<Vec<usize>>,
    /// Members with a row of their own, in the sidebar's order.
    tops: Vec<usize>,
    helpers: Vec<usize>,
    /// The most urgent mark below each member, and its mark lifted by it.
    raw: Vec<Mark>,
    group: Vec<Mark>,
    own: Vec<Mark>,
}

impl Forest {
    fn new(members: &[Member], place: &[Option<usize>], pinned: &dyn Fn(usize) -> bool) -> Self {
        let count = members.len();
        let up: Vec<Option<usize>> = links(members)
            .into_iter()
            .enumerate()
            .map(|(index, link)| link.filter(|_| place[index].is_none() || !pinned(index)))
            .collect();
        let mut below: Vec<Vec<usize>> = vec![Vec::new(); count];
        for (index, parent) in up.iter().enumerate() {
            if let Some(parent) = parent {
                below[*parent].push(index);
            }
        }
        // Parents first. The links hold no circle, so every member is met.
        let mut walk: Vec<usize> = (0..count).filter(|&index| up[index].is_none()).collect();
        let mut next = 0;
        while let Some(&index) = walk.get(next) {
            walk.extend(&below[index]);
            next += 1;
        }

        let mut depth: Vec<Option<usize>> = vec![None; count];
        let mut under: Vec<Option<usize>> = vec![None; count];
        let mut tops = Vec::new();
        for &index in &walk {
            match up[index].and_then(|parent| Some((parent, depth[parent]?))) {
                // At the deepest level the parent's own parent takes it.
                Some((parent, MAX_DEPTH)) => {
                    under[index] = under[parent];
                    depth[index] = Some(MAX_DEPTH);
                }
                Some((parent, level)) => {
                    under[index] = Some(parent);
                    depth[index] = Some(level + 1);
                }
                None if place[index].is_some() => {
                    tops.push(index);
                    depth[index] = Some(0);
                }
                None => {}
            }
        }
        tops.sort_by_key(|&index| place[index]);

        let own: Vec<Mark> = members.iter().map(|member| member.mark).collect();
        let mut helpers = vec![0; count];
        let mut raw = vec![Mark::NoStatus; count];
        let mut group = own.clone();
        let mut kids: Vec<Vec<usize>> = vec![Vec::new(); count];
        for &index in walk.iter().rev() {
            if let Some(parent) = under[index] {
                kids[parent].push(index);
                helpers[parent] += helpers[index] + 1;
                raw[parent] = raw[parent].or(raw[index]).or(own[index]);
                // A helper's own Done stays Idle however deep it is.
                group[parent] = group[parent].or(urgency(reported(own[index]), &[raw[index]]));
            }
        }
        for list in &mut kids {
            list.sort_by_key(|&index| (place[index].is_none(), place[index], index));
        }
        Self {
            kids,
            tops,
            helpers,
            raw,
            group,
            own,
        }
    }

    /// The rows of their own, with the lifted ones moved to their new group.
    fn tops(&self, place: &[Option<usize>], pinned: &dyn Fn(usize) -> bool) -> Vec<usize> {
        let mut lifted = Vec::new();
        let mut rest = Vec::new();
        for &index in &self.tops {
            let pin = pinned(index);
            let (was, now) = (
                section(self.own[index], pin),
                section(self.group[index], pin),
            );
            if now < was {
                lifted.push((now, index));
            } else {
                rest.push((was, index));
            }
        }
        lifted.sort_by_key(|&(section, index)| (section, place[index]));
        let mut lifted = lifted.into_iter().peekable();
        let mut out = Vec::with_capacity(self.tops.len());
        for (section, index) in rest {
            while let Some((_, first)) = lifted.next_if(|(earlier, _)| *earlier < section) {
                out.push(first);
            }
            out.push(index);
        }
        out.extend(lifted.map(|(_, index)| index));
        out
    }
}

/// The part of AGENTS a row is in: Needs you, Error, Pinned, then the rest.
fn section(mark: Mark, pinned: bool) -> u8 {
    match mark {
        Mark::NeedsYou | Mark::Error => mark.rank(),
        _ if pinned => 2,
        _ => mark.rank() + 1,
    }
}
