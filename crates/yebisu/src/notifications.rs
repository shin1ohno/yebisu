//! Connected-only notification policy. No remote text, file paths or replay queue.
//! Modeled on herdr-gpui 398c132a config/notifications.rs and state.rs:755-777.
use crate::{live::Live, shell::HerdrKind};
use sheprd_client::protocol::{
    SemanticNotification, SemanticNotificationKind as Kind, SemanticNotificationSound as Sound,
};
use std::{
    collections::VecDeque,
    sync::{
        Mutex, TryLockError,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
mod preferences;
mod topic;
pub(crate) use preferences::Edits;
pub(crate) use topic::{Corner, Topic};
pub(crate) mod sound;

pub(crate) const LIMIT: usize = 32;
/// How long one pane stays silent after it chimed for the same reason.
const CHIME_AGAIN: Duration = Duration::from_secs(30);
pub(crate) const MAX_AGE: Duration = Duration::from_secs(5);
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Failure {
    Disconnected,
    Incoherent,
    InvalidTarget,
    Stale,
    Duplicate,
    Overflow,
    Muted,
    QuietHours,
    Disabled,
    Inactive,
    Permission(Authorization),
    Native,
    Busy,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Authorization {
    NotDetermined,
    Denied,
    Authorized,
    Provisional,
    Ephemeral,
    Unknown,
}
#[cfg(target_os = "ios")]
impl From<herdr_uikit::Authorization> for Authorization {
    fn from(value: herdr_uikit::Authorization) -> Self {
        match value {
            herdr_uikit::Authorization::NotDetermined => Self::NotDetermined,
            herdr_uikit::Authorization::Denied => Self::Denied,
            herdr_uikit::Authorization::Authorized => Self::Authorized,
            herdr_uikit::Authorization::Provisional => Self::Provisional,
            herdr_uikit::Authorization::Ephemeral => Self::Ephemeral,
            herdr_uikit::Authorization::Unknown => Self::Unknown,
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Route {
    Off,
    Toast,
    System,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Policy {
    pub route: Route,
    pub sound: bool,
    pub volume: u8,
    pub muted: bool,
    pub quiet: Option<(u16, u16)>,
    /// Tell of a finished agent too, not only of one that needs the person.
    pub finished: bool,
    /// Seconds an agent must still wait for the person before that is told;
    /// 0 tells at once (herdr-app #999).
    pub blocked_delay: u16,
    pub corner: Corner,
    /// The number on the app icon. Off: iPadOS asks before it allows one.
    pub badge: bool,
    /// Tell of a long command's end (herdr-app #749).
    pub commands: bool,
}
impl Default for Policy {
    fn default() -> Self {
        Self {
            route: Route::Off,
            sound: true,
            volume: 50,
            muted: false,
            quiet: None,
            finished: true,
            blocked_delay: 0,
            corner: Corner::default(),
            badge: false,
            commands: false,
        }
    }
}
impl Policy {
    /// How long news of `topic` is held before it is told.
    pub fn delay(&self, topic: Topic) -> Duration {
        match topic {
            Topic::NeedsYou => Duration::from_secs(self.blocked_delay.into()),
            _ => Duration::ZERO,
        }
    }
    /// Whether the person wants to be told of `topic` at all.
    pub fn wants(&self, topic: Topic) -> bool {
        match topic {
            Topic::Finished => self.finished,
            Topic::Command => self.commands,
            Topic::NeedsYou | Topic::Update | Topic::Custom => true,
        }
    }
    pub fn suppression(&self, minute: u16) -> Option<Failure> {
        if self.muted {
            return Some(Failure::Muted);
        }
        if let Some((start, end)) = self.quiet {
            let inside = if start <= end {
                minute >= start && minute < end
            } else {
                minute >= start || minute < end
            };
            if inside {
                return Some(Failure::QuietHours);
            }
        }
        None
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Context {
    pub host: String,
    pub herdr: HerdrKind,
    pub generation: u64,
    pub boot: String,
    pub pane: Option<String>,
    pub tab: Option<String>,
    pub workspace: Option<String>,
}
#[derive(Clone)]
pub(crate) struct Event {
    pub boot: String,
    pub pane: Option<String>,
    pub tab: Option<String>,
    pub workspace: Option<String>,
    pub kind: Kind,
    pub sound: Option<Sound>,
    pub received: Instant,
}
impl Event {
    pub fn capture(
        live: &Live,
        event: SemanticNotification,
        now: Instant,
    ) -> Result<Self, Failure> {
        // Only connectedness and the snapshot's boot and panes are needed to
        // accept an event. A snapshot waiting for its surface is a transient
        // projection state, not a reason to drop a notification the server will
        // not resend (herdr-gpui 398c132a state.rs:755-777 checks connection only).
        let snapshot = connected_snapshot(live)?;
        if snapshot.boot_id.is_empty() || snapshot.boot_id.len() > 128 {
            return Err(Failure::InvalidTarget);
        }
        if [&event.pane_id, &event.tab_id, &event.workspace_id]
            .into_iter()
            .flatten()
            .any(|id| id.is_empty() || id.len() > 128 || id.chars().any(char::is_control))
        {
            return Err(Failure::InvalidTarget);
        }
        let result = Self {
            boot: snapshot.boot_id.clone(),
            pane: event.pane_id,
            tab: event.tab_id,
            workspace: event.workspace_id,
            kind: event.kind,
            sound: event.sound,
            received: now,
        };
        result
            .context(String::new(), HerdrKind::Herdr1, 0)
            .validate_snapshot(snapshot, "", 0)?;
        Ok(result)
    }
    pub fn context(&self, host: String, herdr: HerdrKind, generation: u64) -> Context {
        Context {
            host,
            herdr,
            generation,
            boot: self.boot.clone(),
            pane: self.pane.clone(),
            tab: self.tab.clone(),
            workspace: self.workspace.clone(),
        }
    }
    #[cfg(test)]
    pub fn title(&self) -> String {
        Topic::from(self.kind).title(1)
    }
    fn same(&self, other: &Self) -> bool {
        self.sound == other.sound
            && self.boot == other.boot
            && self.pane == other.pane
            && self.tab == other.tab
            && self.workspace == other.workspace
            && self.kind == other.kind
    }
}
fn connected_snapshot(
    live: &Live,
) -> Result<&sheprd_client::protocol::ClientShellSnapshot, Failure> {
    if !live.connected || live.version_mismatch.get().is_some() {
        return Err(Failure::Disconnected);
    }
    live.snapshot.as_deref().ok_or(Failure::Incoherent)
}
fn current(live: &Live) -> Result<&sheprd_client::protocol::ClientShellSnapshot, Failure> {
    if !live.connected || live.version_mismatch.get().is_some() {
        return Err(Failure::Disconnected);
    }
    let (snapshot, surface) = live
        .snapshot
        .as_deref()
        .zip(live.surface.as_deref())
        .ok_or(Failure::Incoherent)?;
    if !crate::live::coherent(snapshot, surface) || live.pending_snapshot.is_some() {
        return Err(Failure::Incoherent);
    }
    Ok(snapshot)
}
impl Context {
    /// The same pane of the same daemon, over whichever connection.
    fn same_pane(&self, other: &Self) -> bool {
        let generation = self.generation;
        *self
            == Self {
                generation,
                ..other.clone()
            }
    }
    pub fn validate(&self, live: &Live, host: &str, generation: u64) -> Result<(), Failure> {
        if !live.connected || live.version_mismatch.get().is_some() {
            return Err(Failure::Disconnected);
        }
        // A mismatch already decided by the newest snapshot (even one still waiting
        // for its surface, e.g. a closed pane or a new boot) must not be masked as
        // incoherence; only a target the newest snapshot still contains can be
        // undecided.
        let newest = live
            .pending_snapshot
            .as_deref()
            .or(live.snapshot.as_deref())
            .ok_or(Failure::Incoherent)?;
        self.validate_snapshot(newest, host, generation)?;
        current(live).map(|_| ())
    }
    /// Re-check this target without blocking the reader thread.
    ///
    /// A held inbox lock or a projection between a snapshot and its surface is
    /// `Undecided`: the caller keeps the target and asks again on a later tick.
    /// Only a decided mismatch is `Invalid`.
    pub fn verdict(&self, inbox: &Mutex<Live>, host: &str, generation: u64) -> Verdict {
        match inbox.try_lock() {
            Ok(live) => Verdict::of(self.validate(&live, host, generation)),
            Err(TryLockError::WouldBlock) => Verdict::Undecided,
            Err(TryLockError::Poisoned(_)) => Verdict::Invalid(Failure::Native),
        }
    }
    fn validate_snapshot(
        &self,
        snapshot: &sheprd_client::protocol::ClientShellSnapshot,
        host: &str,
        generation: u64,
    ) -> Result<(), Failure> {
        if self.host != host || self.generation != generation || self.boot != snapshot.boot_id {
            return Err(Failure::Stale);
        }
        if let Some(pane) = &self.pane {
            if !snapshot.panes.iter().any(|p| {
                &p.pane_id == pane
                    && self.tab.as_ref().is_none_or(|t| t == &p.tab_id)
                    && self.workspace.as_ref().is_none_or(|w| w == &p.workspace_id)
            }) {
                return Err(Failure::InvalidTarget);
            }
        } else if self.tab.is_some() || self.workspace.is_some() {
            return Err(Failure::InvalidTarget);
        }
        Ok(())
    }
}
/// Outcome of re-checking a recorded target against its live reader.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Verdict {
    Valid,
    Invalid(Failure),
    /// The reader holds the inbox lock or the projection is incoherent right now.
    Undecided,
}
impl Verdict {
    pub fn of(result: Result<(), Failure>) -> Self {
        match result {
            Ok(()) => Self::Valid,
            Err(Failure::Incoherent) => Self::Undecided,
            Err(error) => Self::Invalid(error),
        }
    }
}
/// Revocation memory for predicates that must answer immediately (the sound
/// worker and the SDK display predicate). Submission validated the target, so it
/// starts valid; contention never revokes it, and only a decided `Invalid` does.
#[derive(Default)]
pub(crate) struct Validity(AtomicBool);
impl Validity {
    pub fn observe(&self, verdict: Verdict) -> bool {
        if matches!(verdict, Verdict::Invalid(_)) {
            self.0.store(true, Ordering::Release);
        }
        !self.0.load(Ordering::Acquire)
    }
}
/// The last sound played for each pane and kind: the same one again a moment
/// later says nothing new. Only a played one counts, not one that was held
/// back or turned off.
#[derive(Default)]
pub(crate) struct Chimes(VecDeque<(Context, Kind, Instant)>);
impl Chimes {
    pub fn played_lately(&self, target: &Context, kind: Kind, now: Instant) -> bool {
        self.0.iter().any(|(pane, of, at)| {
            *of == kind
                && pane.same_pane(target)
                && now.saturating_duration_since(*at) < CHIME_AGAIN
        })
    }
    pub fn note(&mut self, target: &Context, kind: Kind, now: Instant) {
        self.0
            .retain(|(_, _, at)| now.saturating_duration_since(*at) < CHIME_AGAIN);
        if self.0.len() >= LIMIT {
            self.0.pop_front();
        }
        self.0.push_back((target.clone(), kind, now));
    }
}
#[derive(Clone, Default)]
pub(crate) struct Inbox {
    pub pending: VecDeque<Event>,
    recent: VecDeque<Event>,
    pub failure: Option<Failure>,
}
impl Inbox {
    pub fn push(&mut self, event: Result<Event, Failure>, now: Instant) {
        let event = match event {
            Ok(event) => event,
            Err(error) => {
                self.failure = Some(error);
                return;
            }
        };
        self.recent
            .retain(|old| now.saturating_duration_since(old.received) < Duration::from_secs(2));
        if self.recent.iter().any(|old| old.same(&event)) {
            self.failure = Some(Failure::Duplicate);
            return;
        }
        if self.pending.len() >= LIMIT {
            self.pending.pop_front();
            self.failure = Some(Failure::Overflow);
        }
        if self.recent.len() >= LIMIT {
            self.recent.pop_front();
        }
        self.recent.push_back(event.clone());
        self.pending.push_back(event);
    }
    pub fn clear(&mut self) {
        self.pending.clear();
        self.recent.clear();
    }
}
#[cfg(test)]
mod issue_tests;
#[cfg(test)]
mod tests;
