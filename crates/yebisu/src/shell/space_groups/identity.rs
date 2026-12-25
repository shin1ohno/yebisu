//! Which space a group's member is (#1136).
//!
//! Herdr 1 numbers its spaces `w1`, `w2`, … and numbers them again when the
//! daemon restarts, so an id means a space only together with the daemon's
//! boot. Within one boot a member is its id. After a restart the id says
//! nothing: the member is found again by the name a person gave the space,
//! or by its checkout (repository and branch), and only while exactly one
//! space had that mark before and exactly one has it now. A daemon may list
//! its spaces one after another as it restores them, so an older member is
//! looked for during `RESTORE_WAIT`; then it leaves the group.
//!
//! Herdr 2's document spaces have random ids that stay in the document, and
//! `default` is always the same session. Any other session is its name, which
//! can be used again, so the id of the core that served it must match too.
use super::{Book, Group, SpaceGroups};
use crate::{
    board::snapshot,
    core::{DocRows, SessionInfo},
    shell::{
        HerdrKind,
        herdr2_frame::{HERDR2_SESSION, session::split_space_identity},
        sidebar_list::ListSpace,
    },
    terminal_view::TerminalView,
};
use sheprd_client::protocol::{ClientShellSnapshot, ClientShellWorkspace};
use std::time::{Duration, Instant};

/// The longest id, name, repository or branch kept, in bytes. A longer one
/// is not cut: two could then look alike.
pub(super) const MAX_TEXT: usize = 512;

/// How long after its first list a restarted Herdr 1 may still restore a
/// member's space.
pub(super) const RESTORE_WAIT: Duration = Duration::from_secs(60);

/// What a Herdr 1 space is known by after a restart.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Seen {
    Named(String),
    Checkout { repo: String, branch: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Mark {
    /// The boot the id belongs to, and what else the space is known by.
    Herdr1 { boot: String, seen: Option<Seen> },
    /// The core that served a named session; `None` for an id that is never
    /// used again.
    Herdr2 { core: Option<String> },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Member {
    pub(super) id: String,
    pub(super) mark: Mark,
}

impl Member {
    pub(super) fn kind(&self) -> HerdrKind {
        match self.mark {
            Mark::Herdr1 { .. } => HerdrKind::Herdr1,
            Mark::Herdr2 { .. } => HerdrKind::Herdr2,
        }
    }

    /// The space of the drawn `row`. A Herdr 2 session's core was checked
    /// when its list was read (`settle_herdr2`).
    pub(super) fn is_row(&self, row: &ListSpace) -> bool {
        self.kind() == row.kind
            && self.id == row.entry.id
            && match &self.mark {
                Mark::Herdr1 { boot, .. } => *boot == row.boot,
                Mark::Herdr2 { .. } => true,
            }
    }

    pub(super) fn same_space(&self, other: &Self) -> bool {
        self.id == other.id
            && match (&self.mark, &other.mark) {
                (Mark::Herdr1 { boot: a, .. }, Mark::Herdr1 { boot: b, .. }) => a == b,
                (Mark::Herdr2 { core: a }, Mark::Herdr2 { core: b }) => a == b,
                _ => false,
            }
    }

    fn seen(&self) -> Option<&Seen> {
        match &self.mark {
            Mark::Herdr1 { seen, .. } => seen.as_ref(),
            Mark::Herdr2 { .. } => None,
        }
    }
}

fn kept(text: &str) -> Option<String> {
    let usable = !text.trim().is_empty() && !text.contains(char::is_control);
    (usable && text.len() <= MAX_TEXT).then(|| text.to_owned())
}

fn seen(space: &ClientShellWorkspace) -> Option<Seen> {
    if space.custom_label {
        return kept(&space.label).map(Seen::Named);
    }
    Some(Seen::Checkout {
        repo: kept(&space.worktree.as_ref()?.key)?,
        branch: kept(space.branch.as_deref()?)?,
    })
}

/// How many of `members` are known by `mark`.
fn count<'a>(members: impl IntoIterator<Item = &'a Member>, mark: &Seen) -> usize {
    let members = members.into_iter();
    members.filter(|m| m.seen() == Some(mark)).count()
}

/// Every space of a Herdr 1 snapshot. Spaces that look alike keep no mark.
pub(super) fn herdr1_spaces(shown: &ClientShellSnapshot) -> Vec<Member> {
    let marked = shown
        .workspaces
        .iter()
        .filter(|space| space.workspace_id.len().max(shown.boot_id.len()) <= MAX_TEXT)
        .map(|space| Member {
            id: space.workspace_id.clone(),
            mark: Mark::Herdr1 {
                boot: shown.boot_id.clone(),
                seen: seen(space),
            },
        })
        .collect::<Vec<_>>();
    let mut spaces = marked.clone();
    for space in &mut spaces {
        if let Mark::Herdr1 { seen, .. } = &mut space.mark
            && seen.as_ref().is_some_and(|mark| count(&marked, mark) > 1)
        {
            *seen = None;
        }
    }
    spaces
}

/// The spaces of a Herdr 2 host's sessions that can be told apart later.
fn herdr2_spaces(sessions: &[SessionInfo]) -> Vec<Member> {
    let never_reused = |id: String| Member {
        id,
        mark: Mark::Herdr2 { core: None },
    };
    let mut spaces = Vec::new();
    for session in sessions {
        if session.name == HERDR2_SESSION {
            spaces.push(never_reused(session.name.clone()));
            spaces.extend(
                doc_spaces(session)
                    .into_iter()
                    .flatten()
                    .map(|id| never_reused(format!("{HERDR2_SESSION}\0{id}"))),
            );
        } else if let Some(core) = session.core_id.as_deref().and_then(kept) {
            spaces.push(Member {
                id: session.name.clone(),
                mark: Mark::Herdr2 { core: Some(core) },
            });
        }
    }
    spaces.retain(|space| space.id.len() <= MAX_TEXT);
    spaces
}

/// The ids in `session`'s document, when it was read.
fn doc_spaces(session: &SessionInfo) -> Option<impl Iterator<Item = &str>> {
    match &session.doc.as_ref()?.state {
        DocRows::Readable(spaces) => Some(spaces.iter().map(|space| space.id.as_str())),
        DocRows::Unreadable => None,
    }
}

fn sessions(view: &TerminalView) -> Vec<SessionInfo> {
    let core = view.core.as_ref().filter(|_| view.live.connected);
    let rows = core.map_or_else(Vec::new, |core| core.sessions(view.live.input_epoch));
    if rows.is_empty() {
        view.listed.rows.clone()
    } else {
        rows
    }
}

/// The names of every session `view`'s host lists, when the whole list was
/// read.
pub(super) fn listed_sessions(view: &TerminalView) -> Option<Vec<String>> {
    let core = view.core.as_ref()?;
    let whole = view.live.connected && core.discovered();
    whole.then(|| sessions(view).into_iter().map(|row| row.name).collect())
}

/// The spaces `view`'s host has now.
pub(super) fn spaces(view: &TerminalView) -> Vec<Member> {
    if view.core_mode {
        herdr2_spaces(&sessions(view))
    } else if view.live.connected {
        snapshot(&view.live).map_or_else(Vec::new, herdr1_spaces)
    } else {
        Vec::new()
    }
}

/// The space `view` shows, when it can have been made with "+" just now: a
/// Herdr 1 space or a Herdr 2 document space (#144 decision 10).
pub(super) fn shown_space(view: &TerminalView) -> Option<String> {
    if !view.core_mode {
        return snapshot(&view.live)?.focused_workspace_id.clone();
    }
    if view.core.as_ref()?.name() != HERDR2_SESSION {
        return None;
    }
    let sessions = sessions(view);
    let document = sessions.iter().find(|row| row.name == HERDR2_SESSION)?;
    let selected = document.doc.as_ref()?.selected.as_ref()?;
    Some(format!("{HERDR2_SESSION}\0{selected}"))
}

impl Book {
    /// Moves `groups` to the spaces listed `now`: whether they changed, and
    /// whether a member of an older boot is still missing, which stays only
    /// while `restoring`.
    fn herdr1_changes(
        groups: &mut [Group],
        now: &[Member],
        boot: &str,
        restoring: bool,
    ) -> (bool, bool) {
        let (mut changed, mut missing) = (false, false);
        // Members of an earlier boot, before any is moved to this one.
        let stale = groups
            .iter()
            .flat_map(|group| &group.members)
            .filter(|m| !matches!(&m.mark, Mark::Herdr1 { boot: b, .. } if b == boot))
            .cloned()
            .collect::<Vec<_>>();
        for group in groups {
            group.members.retain_mut(|member| {
                let Mark::Herdr1 { boot: held, .. } = &member.mark else {
                    return true;
                };
                let current = held == boot;
                let found = if current {
                    now.iter().find(|space| space.id == member.id)
                } else {
                    member
                        .seen()
                        .filter(|mark| count(&stale, mark) == 1)
                        .and_then(|mark| now.iter().find(|space| space.seen() == Some(mark)))
                };
                if found.is_none() && !current && restoring {
                    missing = true;
                    return true;
                }
                changed |= found != Some(&*member);
                if let Some(space) = found {
                    member.clone_from(space);
                }
                found.is_some()
            });
        }
        (changed, missing)
    }

    pub(super) fn settle_herdr1(&mut self, host: &str, shown: &ClientShellSnapshot, now: Instant) {
        // An empty list may be a daemon still starting: it settles nothing.
        if shown.boot_id.is_empty() || shown.workspaces.is_empty() {
            return;
        }
        let Some(groups) = self.hosts.get_mut(host) else {
            return;
        };
        let boot = &shown.boot_id;
        let until = match self.restoring.get(host) {
            Some((of, until)) if of == boot => *until,
            _ => now + RESTORE_WAIT,
        };
        let (changed, missing) =
            Self::herdr1_changes(groups, &herdr1_spaces(shown), boot, now < until);
        if missing {
            let restoring = (boot.clone(), until);
            self.restoring.insert(host.to_owned(), restoring);
        } else {
            self.restoring.remove(host);
        }
        if changed {
            self.revision += 1;
            self.drop_empty(host);
        }
    }

    fn settle_herdr2(&mut self, host: &str, sessions: &[SessionInfo]) {
        let Some(groups) = self.hosts.get_mut(host) else {
            return;
        };
        let mut changed = false;
        for group in groups {
            group.members.retain(|member| {
                let Mark::Herdr2 { core } = &member.mark else {
                    return true;
                };
                let (name, space) = split_space_identity(&member.id);
                let session = sessions.iter().find(|row| row.name == name);
                let keep = match (space, core) {
                    // Closed once a document that was read lacks it.
                    (Some(id), _) => session
                        .and_then(doc_spaces)
                        .map(|spaces| spaces.collect::<Vec<_>>())
                        .is_none_or(|ids| ids.is_empty() || ids.contains(&id)),
                    // The name is in use again on another core. A session
                    // that is not listed may only not have answered.
                    (None, Some(core)) => session
                        .and_then(|row| row.core_id.as_ref())
                        .is_none_or(|now| now == core),
                    (None, None) => true,
                };
                changed |= !keep;
                keep
            });
        }
        if changed {
            self.revision += 1;
            self.drop_empty(host);
        }
    }

    /// Frees the room of sessions that `listed`, the names of a whole list,
    /// no longer has. One that did not answer is still listed.
    pub(super) fn drop_ended_sessions(&mut self, host: &str, listed: &[String]) {
        let Some(groups) = self.hosts.get_mut(host) else {
            return;
        };
        let mut dropped = false;
        for group in groups {
            let before = group.members.len();
            group.members.retain(|member| {
                !matches!(&member.mark, Mark::Herdr2 { core: Some(_) })
                    || listed.contains(&member.id)
            });
            dropped |= group.members.len() != before;
        }
        if dropped {
            self.revision += 1;
            self.drop_empty(host);
        }
    }
}

impl SpaceGroups {
    /// A Herdr 1 snapshot of `host` arrived: members follow it.
    pub(in crate::shell) fn settle_herdr1(&self, host: &str, shown: &ClientShellSnapshot) {
        if let Ok(mut book) = self.book.try_borrow_mut() {
            book.settle_herdr1(host, shown, Instant::now());
        }
    }

    /// The same for the session list of a connected Herdr 2 `host`.
    pub(in crate::shell) fn settle_herdr2(&self, host: &str, sessions: &[SessionInfo]) {
        if let Ok(mut book) = self.book.try_borrow_mut() {
            book.settle_herdr2(host, sessions);
        }
    }
}
