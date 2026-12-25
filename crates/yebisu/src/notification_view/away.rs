//! Notifications that outlive their connection. Background gives the links
//! up, and the automatic return makes new ones: a tap still leads to the
//! pane it is about, found again by its host, its daemon's boot and its id.
//! The tap never dials; it waits a while for a return that is under way.
use super::{Posted, State};
use crate::{
    app::Smoke,
    notifications::{Failure, Verdict},
};
use gpui::Context;
use std::{
    collections::VecDeque,
    time::{Duration, Instant},
};

/// How long after its event a tap still opens the pane.
pub(super) const OPENS: Duration = Duration::from_secs(300);
/// How long a tap waits for the connection to be back.
const WAITS: Duration = Duration::from_secs(60);
/// Most notifications kept, as many as are kept while connected.
const KEPT: usize = 64;

#[derive(Default)]
pub(super) struct Away {
    pub(super) kept: VecDeque<Posted>,
    /// The tapped one whose host is not back yet, and when it was tapped.
    tapped: Option<(Posted, Instant)>,
}

impl Away {
    pub(super) fn keep(&mut self, posted: Posted) {
        while self.kept.len() >= KEPT {
            self.kept.pop_front();
        }
        self.kept.push_back(posted);
    }
}

impl State {
    /// The connections go, by Background: what waits to be
    /// shown is dropped, what the system shows stays and can be tapped.
    pub(crate) fn leave(&mut self) {
        let posted = std::mem::take(&mut self.posted);
        let mut away = std::mem::take(&mut self.away);
        let finished = std::mem::take(&mut self.finished);
        self.invalidate();
        self.finished = finished;
        for posted in posted {
            away.keep(posted);
        }
        self.away = away;
    }

    /// The person went on by hand: a tap that still waits is over.
    pub(crate) fn drop_tapped(&mut self) {
        self.away.tapped = None;
    }

    /// Takes the kept notification `tag` for a tap at `now`; false when
    /// there is none.
    pub(super) fn tap_away(&mut self, tag: &str, now: Instant) -> bool {
        let at = self.away.kept.iter().position(|kept| kept.tag == tag);
        let Some(posted) = at.and_then(|at| self.away.kept.remove(at)) else {
            return false;
        };
        self.away.tapped = Some((posted, now));
        true
    }

    /// Every tag kept, for the system to forget.
    #[cfg(target_os = "ios")]
    pub(super) fn away_tags(&self) -> impl Iterator<Item = String> + '_ {
        self.away.kept.iter().map(|kept| kept.tag.clone())
    }
}

impl Smoke {
    /// Whether `target`'s host is still there and only its connection went:
    /// that takes no pane away.
    pub(super) fn link_is_lost(&self, target: &super::TargetContext) -> bool {
        self.notification_terminal(target).is_some_and(|terminal| {
            let link = &terminal.link;
            let verdict = target.verdict(&link.inbox, &terminal.reconnect.target, link.generation);
            terminal.reconnect.suspended
                || link.generation != target.generation
                || matches!(verdict, Verdict::Invalid(Failure::Disconnected))
        })
    }

    /// Opens the pane of a tapped notification once its host is back.
    pub(super) fn open_tapped(&mut self, now: Instant, cx: &mut Context<Self>) {
        let Some((posted, tapped)) = self.notifications.away.tapped.take() else {
            return;
        };
        let late = now.saturating_duration_since(posted.received) > OPENS;
        let opened = if late || now.saturating_duration_since(tapped) > WAITS {
            Err(Failure::Stale)
        } else {
            self.tapped_target(&posted)
        };
        match opened {
            Ok(Some(target)) => {
                if let Err(error) = self.focus_notified(&target) {
                    if error == Failure::Busy {
                        self.notifications.away.tapped = Some((posted, tapped));
                    } else {
                        self.notifications.fail(error);
                    }
                }
            }
            // Not back yet.
            Ok(None) => {
                self.notifications.away.tapped = Some((posted, tapped));
                return;
            }
            Err(error) => self.notifications.fail(error),
        }
        cx.notify();
    }

    /// The target on the connection its host has now; `None` while there is
    /// none, or its panes are not known yet.
    fn tapped_target(&self, posted: &Posted) -> Result<Option<super::TargetContext>, Failure> {
        let terminal = self
            .notification_terminal(&posted.target)
            .ok_or(Failure::Disconnected)?;
        let link = &terminal.link;
        if terminal.reconnect.suspended || link.handle.is_none() || !terminal.live.connected {
            return Ok(None);
        }
        let target = super::TargetContext {
            generation: link.generation,
            ..posted.target.clone()
        };
        match target.verdict(&link.inbox, &terminal.reconnect.target, link.generation) {
            Verdict::Valid => Ok(Some(target)),
            Verdict::Invalid(Failure::Disconnected) | Verdict::Undecided => Ok(None),
            Verdict::Invalid(error) => Err(error),
        }
    }
}
