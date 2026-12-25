//! Joins notifications of one topic that come close together, and hands
//! them to the system one at a time: iPadOS takes one request at once and
//! refuses the others, so a burst used to lose all but its first.
use super::State;
use crate::{
    notifications::{self, Failure, Topic},
    shell::HerdrKind,
};
use gpui::SystemNotification;
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// Notifications of one topic this close together are one.
const JOIN: Duration = Duration::from_secs(3);
/// Most agents one notification counts.
const MOST: usize = 99;

/// Whether a notification that waited is still wanted.
pub(super) type Wanted = Arc<dyn Fn() -> bool + Send + Sync>;

/// The notifications joined last, of one topic from one kind of Herdr.
pub(super) struct Join {
    topic: Topic,
    herdr: HerdrKind,
    who: Vec<String>,
    at: Instant,
    /// One sound for all of them.
    sounded: bool,
    /// The system notification that tells of them.
    tag: Option<String>,
}

pub(super) struct Post {
    pub(super) tag: String,
    title: String,
    /// Notifications this one stands in for.
    replaces: Vec<String>,
    wanted: Wanted,
}

impl State {
    /// Counts `who` among the recent ones of `topic`; how many they are.
    pub(super) fn join(
        &mut self,
        topic: Topic,
        herdr: HerdrKind,
        who: &str,
        now: Instant,
    ) -> usize {
        let same = |join: &Join| join.topic == topic && join.herdr == herdr;
        self.joins
            .retain(|join| !same(join) || now.saturating_duration_since(join.at) < JOIN);
        if let Some(join) = self.joins.iter_mut().find(|join| same(join)) {
            join.at = now;
            if join.who.len() < MOST && !join.who.iter().any(|known| known == who) {
                join.who.push(who.to_owned());
            }
            return join.who.len();
        }
        self.joins.push(Join {
            topic,
            herdr,
            who: vec![who.to_owned()],
            at: now,
            sounded: false,
            tag: None,
        });
        1
    }

    /// Whether the joined notifications of `topic` have no sound yet; from
    /// now on they have.
    pub(super) fn first_sound(&mut self, topic: Topic, herdr: HerdrKind) -> bool {
        let mut joins = self.joins.iter_mut();
        joins
            .find(|join| join.topic == topic && join.herdr == herdr)
            .is_none_or(|join| !std::mem::replace(&mut join.sounded, true))
    }

    /// How many system notifications wait for their turn.
    #[cfg(test)]
    pub(crate) fn waiting_posts(&self) -> usize {
        self.outbox.len()
    }

    /// Queues a system notification of `count` joined ones; returns its tag.
    pub(super) fn send(
        &mut self,
        topic: Topic,
        herdr: HerdrKind,
        count: usize,
        wanted: Wanted,
    ) -> String {
        let tag = self.next_tag();
        let mut replaces = Vec::new();
        let mut joins = self.joins.iter_mut();
        if let Some(join) = joins.find(|join| join.topic == topic && join.herdr == herdr)
            && let Some(old) = join.tag.replace(tag.clone())
        {
            match self.outbox.iter().position(|post| post.tag == old) {
                Some(at) => {
                    replaces = self
                        .outbox
                        .remove(at)
                        .map_or_else(Vec::new, |post| post.replaces);
                }
                None => replaces.push(old),
            }
        }
        self.queue(Post {
            tag: tag.clone(),
            title: topic.title(count),
            replaces,
            wanted,
        });
        tag
    }

    /// Everyone that the joined notification of `topic` tells of.
    pub(super) fn joined(&self, topic: Topic, herdr: HerdrKind) -> Vec<String> {
        let mut joins = self.joins.iter();
        joins
            .find(|join| join.topic == topic && join.herdr == herdr)
            .map_or_else(Vec::new, |join| join.who.clone())
    }

    /// The next joined notification of `topic` does not count `who`.
    pub(super) fn leave_join(&mut self, topic: Topic, herdr: HerdrKind, who: &str) {
        for join in &mut self.joins {
            if join.topic == topic && join.herdr == herdr {
                join.who.retain(|known| known != who);
            }
        }
    }

    /// Drops the notifications `tags` that the system has not been given.
    pub(super) fn unsend(&mut self, tags: &[String]) {
        self.outbox.retain(|post| !tags.contains(&post.tag));
    }

    fn queue(&mut self, post: Post) {
        if self.outbox.len() >= notifications::LIMIT {
            self.outbox.pop_front();
            self.fail(Failure::Overflow);
        }
        self.outbox.push_back(post);
    }

    /// Settings' "Send test notification": the person asked, so Delivery,
    /// Mute and Quiet hours do not hold it back.
    pub(crate) fn send_test(&mut self) {
        let tag = self.next_tag();
        self.note("Notifications: test sent; look for the banner");
        self.queue(Post {
            tag,
            title: "Test notification".into(),
            replaces: Vec::new(),
            wanted: Arc::new(|| true),
        });
    }

    /// Hands the next queued notification to the system, once the last one
    /// was answered.
    pub(super) fn flush_outbox(&mut self) {
        if self.sending {
            return;
        }
        let Some(post) = self.outbox.pop_front() else {
            return;
        };
        self.sending = true;
        #[cfg(test)]
        self.sent.push((post.tag.clone(), post.title.clone()));
        let notification = SystemNotification {
            tag: post.tag.into(),
            title: post.title.into(),
            body: "Open current status in yebisu".into(),
            actions: vec![],
        };
        let (sender, epoch, wanted) = (self.sender.clone(), self.epoch, post.wanted);
        #[cfg(target_os = "ios")]
        {
            if !post.replaces.is_empty() {
                herdr_uikit::remove_notifications(&post.replaces);
            }
            herdr_uikit::post_notification_when(
                notification,
                move || wanted(),
                move |result| {
                    let result = result.map_err(|e| match e {
                        herdr_uikit::NotificationError::Permission(state) => {
                            Failure::Permission(state.into())
                        }
                        herdr_uikit::NotificationError::Busy => Failure::Busy,
                        herdr_uikit::NotificationError::Cancelled => Failure::Stale,
                        _ => Failure::Native,
                    });
                    let _ = sender.try_send((epoch, result));
                },
            );
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = (notification, wanted, post.replaces);
            let _ = sender.try_send((epoch, Err(Failure::Native)));
        }
    }

    pub(super) fn next_tag(&mut self) -> String {
        self.sequence = self.sequence.wrapping_add(1);
        format!("yebisu-{}-{}", self.session, self.sequence)
    }
}
