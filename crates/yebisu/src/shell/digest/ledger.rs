//! What each agent did since the owner last had it on the screen, kept over
//! restarts. Plain data: the time and what was observed are arguments.
//!
//! An agent's news (it waits, it failed, it finished) is *seen* once its
//! terminal was really on the screen (`Smoke::note_on_screen`) or the owner
//! said so; being listed somewhere is not enough.
use crate::shell::{HerdrKind, sidebar::AgentIdentity, sidebar_status::SidebarStatus};
use std::collections::BTreeMap;

/// An agent its connected host no longer lists is forgotten after this many
/// seconds: right after a reconnect a list can be incomplete.
const GONE_AFTER: u64 = 120;
/// `looked` alone is worth writing only this often, seconds.
const LOOK_STEP: u64 = 60;

/// Seconds since 1970, as the file holds them.
pub(crate) type Unix = u64;
/// One connection of a host.
pub(crate) type Link = (String, HerdrKind);

/// Something the owner should know of an agent, in order of need.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum News {
    Waits,
    Failed,
    Finished,
}

/// One agent as its host reports it now.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Sight {
    pub(crate) pane: String,
    pub(crate) name: String,
    pub(crate) space: Option<String>,
    /// The agent's kind (`AgentIcon::label`).
    pub(crate) app: String,
    pub(crate) status: SidebarStatus,
    /// Herdr 1's daemon boot and state sequence; empty and 0 on Herdr 2.
    pub(crate) boot: String,
    pub(crate) seq: u64,
    /// `print` of the words its status report carries. The words themselves
    /// are never written to the file.
    pub(crate) said: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) sight: Sight,
    pub(crate) news: Option<News>,
    pub(crate) seen: bool,
    /// When it began, if this iPad was connected then.
    pub(crate) since: Option<Unix>,
    /// Since when its connected host does not list it.
    gone: Option<Unix>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Ledger {
    /// When the owner last touched or typed.
    pub(crate) looked: Option<Unix>,
    pub(super) entries: BTreeMap<AgentIdentity, Entry>,
    /// When each connection was last live.
    pub(super) live: BTreeMap<Link, Unix>,
    /// Moves with every change worth writing.
    pub(super) revision: u64,
}

/// A short fingerprint, the same in every build (FNV-1a).
pub(crate) fn print(text: &str) -> u64 {
    text.bytes().fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
        (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
    })
}

impl Entry {
    fn first(sight: Sight, news: Option<News>, since: Option<Unix>) -> Self {
        Self {
            sight,
            news,
            seen: news.is_none(),
            since,
            gone: None,
        }
    }

    /// An entry as the file holds it.
    pub(super) fn restored(
        sight: Sight,
        news: Option<News>,
        seen: bool,
        since: Option<Unix>,
    ) -> Self {
        Self {
            seen,
            ..Self::first(sight, news, since)
        }
    }

    /// Whether `now` still reports what this entry holds.
    fn reports(&self, kind: HerdrKind, now: &Sight) -> bool {
        let was = &self.sight;
        if was.status != now.status {
            return false;
        }
        match kind {
            // A daemon that started again counts from the beginning.
            HerdrKind::Herdr1 => was.boot != now.boot || was.seq == now.seq,
            // The words of a working or idle agent change all the time.
            HerdrKind::Herdr2 => news_of(now.status).is_none() || was.said == now.said,
        }
    }
}

fn news_of(status: SidebarStatus) -> Option<News> {
    match status {
        SidebarStatus::NeedsYou => Some(News::Waits),
        SidebarStatus::Error => Some(News::Failed),
        SidebarStatus::Done => Some(News::Finished),
        _ => None,
    }
}

/// The entry after `before` once the agent reports `now`.
fn next(kind: HerdrKind, before: Option<&Entry>, now: Sight, at: Option<Unix>) -> Entry {
    let news = news_of(now.status);
    let Some(before) = before else {
        return Entry::first(now, news, at);
    };
    if now.status == SidebarStatus::Idle {
        let finished = before.news == Some(News::Finished);
        match kind {
            // Herdr 1 calls a finished agent idle once a client showed it.
            HerdrKind::Herdr1 if finished => {
                return Entry {
                    seen: true,
                    ..Entry::first(now, Some(News::Finished), before.since)
                };
            }
            // A Herdr 2 program says so itself when it is ready again.
            HerdrKind::Herdr2 if finished => {
                return Entry {
                    seen: before.seen,
                    ..Entry::first(now, Some(News::Finished), before.since)
                };
            }
            HerdrKind::Herdr2 if before.sight.status == SidebarStatus::Working => {
                return Entry::first(now, Some(News::Finished), at);
            }
            _ => {}
        }
    }
    Entry::first(now, news, at)
}

impl Ledger {
    /// Takes one complete list of a connected host, observed at `now`.
    pub(crate) fn observe(&mut self, link: &Link, sights: Vec<Sight>, now: Unix, followed: bool) {
        let (host, kind) = link;
        self.live.insert(link.clone(), now);
        for (id, entry) in &mut self.entries {
            if id.host == *host
                && id.kind == *kind
                && !sights.iter().any(|sight| sight.pane == id.pane)
            {
                entry.gone.get_or_insert(now);
            }
        }
        let known = self.entries.len();
        self.entries.retain(|_, entry| {
            entry
                .gone
                .is_none_or(|gone| now.saturating_sub(gone) < GONE_AFTER)
        });
        let mut changed = self.entries.len() != known;
        for sight in sights {
            let id = AgentIdentity {
                host: host.clone(),
                kind: *kind,
                pane: sight.pane.clone(),
            };
            match self.entries.get_mut(&id) {
                Some(entry) if entry.reports(*kind, &sight) => {
                    entry.gone = None;
                    if entry.sight != sight {
                        entry.sight = sight;
                        changed = true;
                    }
                }
                before => {
                    // A change found on connecting began some time before.
                    let at = followed.then_some(now);
                    let entry = next(*kind, before.as_deref(), sight, at);
                    self.entries.insert(id, entry);
                    changed = true;
                }
            }
        }
        self.revision += u64::from(changed);
    }

    /// The connection ended at `at`.
    pub(crate) fn lost(&mut self, link: &Link, at: Unix) {
        if self.live.insert(link.clone(), at) != Some(at) {
            self.revision += 1;
        }
    }

    pub(crate) fn get(&self, id: &AgentIdentity) -> Option<&Entry> {
        self.entries.get(id)
    }

    /// Whether `id` finished or failed and was not on the screen since.
    pub(crate) fn is_new(&self, id: &AgentIdentity) -> bool {
        self.entries.get(id).is_some_and(|entry| {
            !entry.seen && matches!(entry.news, Some(News::Failed | News::Finished))
        })
    }

    /// `id` was on the screen; whether that was news.
    pub(crate) fn see(&mut self, id: &AgentIdentity) -> bool {
        let Some(entry) = self.entries.get_mut(id).filter(|entry| !entry.seen) else {
            return false;
        };
        entry.seen = true;
        self.revision += 1;
        true
    }

    /// The owner says that everything was seen. A question still waits.
    pub(crate) fn see_all(&mut self) {
        for entry in self.entries.values_mut() {
            entry.seen = true;
        }
        self.revision += 1;
    }

    /// The owner touched or typed at `now`.
    pub(crate) fn look(&mut self, now: Unix) {
        let before = self.looked.replace(now);
        let step = before.is_none_or(|before| now.saturating_sub(before) >= LOOK_STEP);
        self.revision += u64::from(step);
    }

    /// Whether the owner has been away for `minutes`; also when this iPad
    /// never saw a look.
    pub(crate) fn away(&self, now: Unix, minutes: u64) -> bool {
        self.looked
            .is_none_or(|looked| now.saturating_sub(looked) >= minutes.saturating_mul(60))
    }

    /// A deleted saved host: nothing of it stays.
    pub(crate) fn forget_host(&mut self, host: &str) {
        let known = (self.entries.len(), self.live.len());
        self.entries.retain(|id, _| id.host != host);
        self.live.retain(|(name, _), _| name != host);
        self.revision += u64::from(known != (self.entries.len(), self.live.len()));
    }
}

#[cfg(test)]
#[path = "ledger_tests.rs"]
mod checks;
