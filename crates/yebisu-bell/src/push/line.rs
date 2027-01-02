//! Everything the planner keeps about one device.

use super::{
    ActivityView, Pace, PushDevice, TokenKind,
    activity::{Activity, Due},
    queue::Queue,
};
use crate::apns::{DeviceToken, Host};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};
use tokio::{sync::watch, time::Instant};

/// A token and the registration it came from: what Apple called dead, until the
/// device registers it anew.
#[derive(Debug, PartialEq, Eq)]
struct Registered {
    token: DeviceToken,
    environment: Host,
    registered_ms: u64,
}

impl Registered {
    fn of(device: &PushDevice, kind: TokenKind) -> Option<Self> {
        Some(Self {
            token: device.token(kind)?.clone(),
            environment: device.environment,
            registered_ms: device.registered_ms,
        })
    }
}

/// Everything about one device.
#[derive(Debug)]
pub(super) struct Line {
    pub(super) device: Arc<PushDevice>,
    pub(super) seq: u64,
    pub(super) queue: Queue,
    pub(super) activity: Activity,
    dead: HashMap<TokenKind, Registered>,
    /// Where Apple refused the last push itself.
    pub(super) refused: HashSet<TokenKind>,
    /// Calls back the activity push that is on its way.
    pub(super) calls_back: Option<watch::Sender<bool>>,
    /// The device was removed while its activity ran, and that one has to end.
    pub(super) ends_activity: bool,
}

impl Line {
    /// Counting from the wall clock keeps `seq` growing over a restart, when the
    /// questions of other hosts stay open and their devices remember numbers.
    pub(super) fn new(device: PushDevice, now_ms: u64) -> Self {
        Self {
            device: Arc::new(device),
            seq: now_ms,
            queue: Queue::default(),
            activity: Activity::default(),
            dead: HashMap::new(),
            refused: HashSet::new(),
            calls_back: None,
            ends_activity: false,
        }
    }

    /// The device was removed. It gets no more news, and nothing that is under
    /// way; only the last words that [`Queue::leave`] tells of.
    pub(super) fn leave(&mut self) {
        if self.usable(TokenKind::Alert) {
            self.queue.leave();
        } else {
            self.queue = Queue::default();
        }
        self.calls_back = None;
        self.ends_activity = self.usable(TokenKind::Activity);
    }

    pub(super) fn usable(&self, kind: TokenKind) -> bool {
        Registered::of(&self.device, kind).is_some_and(|token| self.dead.get(&kind) != Some(&token))
    }

    /// Whether the device has not registered anew since it looked like `then`.
    pub(super) fn is_current(&self, then: &PushDevice, kind: TokenKind) -> bool {
        Registered::of(&self.device, kind) == Registered::of(then, kind)
    }

    /// Apple called the token dead that the device named `then`.
    pub(super) fn token_died(&mut self, then: &PushDevice, kind: TokenKind) {
        if let Some(dead) = Registered::of(then, kind) {
            self.dead.insert(kind, dead);
        }
    }

    pub(super) fn activity_due(
        &self,
        view: &ActivityView,
        times: (Instant, u64),
        pace: &Pace,
    ) -> Option<Due> {
        let usable = |kind| self.usable(kind);
        self.activity.due(&self.device, usable, view, times, pace)
    }

    pub(super) fn replace(&mut self, device: PushDevice) {
        let old = std::mem::replace(&mut self.device, Arc::new(device));
        let changed = |kind| Registered::of(&old, kind) != Registered::of(&self.device, kind);
        if changed(TokenKind::Alert) {
            self.queue.token_changed();
        }
        if old.token(TokenKind::Activity) != self.device.token(TokenKind::Activity) {
            self.activity.token_changed();
        }
    }
}
