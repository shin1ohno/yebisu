//! What a remote window brings of sounds, notifications and the badge
//! (docs/remote-scene.md). The host is untrusted: its words are cut and named as
//! its own, and it gets no more noise than these limits, the person's settings and
//! iPadOS allow. All of it ends with the window.
use super::{NoteAbout, State};
use crate::{
    app::Smoke,
    notifications::{Failure, Route, sound::Source},
};
use gpui::{Context, SystemNotification, Window};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

/// Sounds within [`MINUTE`]; more are not played.
const MAX_SOUNDS: usize = 8;
const MINUTE: Duration = Duration::from_secs(60);
/// Notifications of the host that iPadOS shows at a time. An older one goes.
const MAX_POSTED: usize = 16;
/// Bytes of the title, as herdr-uikit takes them, and of the words.
const MAX_TITLE: usize = 120;
const MAX_WORDS: usize = 900;

/// What the open remote window has brought.
#[derive(Default)]
pub(super) struct Remote {
    /// When its last sounds began.
    sounds: VecDeque<Instant>,
    /// Ends the sound that plays.
    playing: Option<Arc<AtomicBool>>,
    /// Tags for iPadOS, and the host's own.
    posted: VecDeque<(String, String)>,
    badge: u32,
}

impl Remote {
    fn may_sound(&mut self, now: Instant) -> bool {
        let is_old = |at: &Instant| now.saturating_duration_since(*at) >= MINUTE;
        while self.sounds.front().is_some_and(is_old) {
            self.sounds.pop_front();
        }
        let has_room = self.sounds.len() < MAX_SOUNDS;
        if has_room {
            self.sounds.push_back(now);
        }
        has_room
    }
}

/// The beginning of `text` in so many bytes.
fn cut(text: &str, most: usize) -> &str {
    let mut end = most.min(text.len());
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    text.get(..end).unwrap_or_default()
}

impl State {
    /// Plays a sound of the host, once: not in the background, not in quiet hours,
    /// and not where the person has turned sounds off. iPadOS leaves it out in
    /// silent mode.
    fn play_for_host(&mut self, source: Source, minute: u16, now: Instant) -> Result<(), Failure> {
        if !self.active {
            return Err(Failure::Inactive);
        }
        if !self.policy.sound {
            return Err(Failure::Disabled);
        }
        if let Some(why) = self.policy.suppression(minute) {
            return Err(why);
        }
        if !self.remote.may_sound(now) {
            return Err(Failure::Busy);
        }
        self.end_host_sound();
        let goes_on = Arc::new(AtomicBool::new(true));
        self.remote.playing = Some(goes_on.clone());
        let volume = self.policy.volume;
        let current = Arc::new(move || goes_on.load(Ordering::Acquire));
        self.sounds()?.submit(source, volume, current)
    }

    fn end_host_sound(&mut self) {
        if let Some(playing) = self.remote.playing.take() {
            playing.store(false, Ordering::Release);
        }
    }

    /// Words of the host in yebisu's own note. A press on it tells the host.
    fn note_for_host(&mut self, words: String, tag: String) {
        self.set_status(words);
        self.about = Some(NoteAbout::Host(tag));
    }

    /// Asks iPadOS to show it, if the person wants that and the app is behind.
    /// Once iPadOS has suspended the app, nothing arrives that could be shown.
    fn post_for_host(&mut self, title: &str, words: &str, tag: String) {
        if self.policy.route != Route::System {
            return;
        }
        self.end_posted(&tag);
        let Some(sequence) = self.sequence.checked_add(1) else {
            return;
        };
        self.sequence = sequence;
        let own = format!("yebisu-host-{}-{sequence}", self.session);
        if self.remote.posted.len() >= MAX_POSTED
            && let Some((old, _)) = self.remote.posted.pop_front()
        {
            remove(vec![old]);
        }
        self.remote.posted.push_back((own.clone(), tag));
        post(SystemNotification {
            tag: own.into(),
            title: cut(title, MAX_TITLE).to_owned().into(),
            body: cut(words, MAX_WORDS).to_owned().into(),
            actions: vec![],
        });
    }

    fn end_posted(&mut self, tag: &str) {
        let (gone, kept) = std::mem::take(&mut self.remote.posted)
            .into_iter()
            .partition(|(_, host)| !tag.is_empty() && host == tag);
        self.remote.posted = kept;
        let gone: VecDeque<(String, String)> = gone;
        if !gone.is_empty() {
            remove(gone.into_iter().map(|(own, _)| own).collect());
        }
    }

    /// The window is closed: nothing of its host goes on.
    fn forget_host(&mut self) {
        self.end_host_sound();
        if matches!(self.about, Some(NoteAbout::Host(_))) {
            self.set_status("");
        }
        let posted = std::mem::take(&mut self.remote.posted);
        if !posted.is_empty() {
            remove(posted.into_iter().map(|(own, _)| own).collect());
        }
        self.show_badge(0);
    }

    fn show_badge(&mut self, count: u32) {
        if self.remote.badge != count {
            self.remote.badge = count;
            native::badge(count);
        }
    }
}

impl Smoke {
    pub(crate) fn play_for_host(&mut self, source: Source) {
        if let Err(why) =
            self.notifications
                .play_for_host(source, super::minute_now(), Instant::now())
        {
            tracing::debug!(?why, "a sound of the host was left out");
        }
    }

    pub(crate) fn end_host_sound(&mut self) {
        self.notifications.end_host_sound();
    }

    /// A notification of the host `name`.
    pub(crate) fn notify_for_host(
        &mut self,
        name: &str,
        words: String,
        tag: String,
        cx: &mut Context<Self>,
    ) {
        if self
            .notifications
            .policy
            .suppression(super::minute_now())
            .is_some()
        {
            return;
        }
        if self.notifications.active {
            self.notifications.note_for_host(words, tag);
            cx.notify();
        } else {
            self.notifications.post_for_host(name, &words, tag);
        }
    }

    /// The notification with this tag is no longer true.
    pub(crate) fn end_notification_of_host(&mut self, tag: &str, cx: &mut Context<Self>) {
        self.notifications.end_posted(tag);
        let is_shown =
            matches!(&self.notifications.about, Some(NoteAbout::Host(shown)) if shown == tag);
        if is_shown && !tag.is_empty() {
            self.notifications.set_status("");
            cx.notify();
        }
    }

    pub(crate) fn show_host_badge(&mut self, count: u32) {
        self.notifications.show_badge(count);
    }

    /// The remote window is closed.
    pub(crate) fn forget_host_notes(&mut self) {
        self.notifications.forget_host();
    }

    /// The person pressed the note on the screen.
    pub(super) fn press_note(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(NoteAbout::Host(tag)) = self.notifications.about.take() {
            self.notifications.set_status("");
            self.tell_host_opened(tag, cx);
            cx.notify();
        }
    }

    /// The person pressed a notification of iPadOS. False if it is none of a host.
    pub(super) fn open_host_notification(&mut self, own: &str, cx: &mut Context<Self>) -> bool {
        let posted = &mut self.notifications.remote.posted;
        let Some(at) = posted.iter().position(|(tag, _)| tag == own) else {
            // One of a window that is closed.
            return own.starts_with("yebisu-host-");
        };
        if let Some((_, tag)) = posted.remove(at) {
            self.tell_host_opened(tag, cx);
        }
        true
    }

    fn tell_host_opened(&self, tag: String, cx: &mut Context<Self>) {
        // Without a tag the host could not tell which one it was.
        if let Some(surface) = self.remote_surface().filter(|_| !tag.is_empty()) {
            surface.update(cx, |surface, _| surface.notification_opened(tag));
        }
    }
}

#[cfg(test)]
impl Smoke {
    /// The tags of what iPadOS shows for the host.
    pub(crate) fn posted_for_host(&self) -> Vec<String> {
        let posted = self.notifications.remote.posted.iter();
        posted.map(|(own, _)| own.clone()).collect()
    }
}

#[cfg(target_os = "ios")]
fn post(notification: SystemNotification) {
    herdr_uikit::post_notification(notification, |result| {
        if let Err(why) = result {
            tracing::debug!(?why, "a notification of the host was not shown");
        }
    });
}

#[cfg(not(target_os = "ios"))]
fn post(notification: SystemNotification) {
    let _ = notification;
}

fn remove(tags: Vec<String>) {
    #[cfg(target_os = "ios")]
    herdr_uikit::remove_notifications(&tags);
    #[cfg(not(target_os = "ios"))]
    let _ = tags;
}

/// The badge on the app's icon. herdr-uikit asks for alerts only and has no call
/// for it.
pub(super) mod native {
    /// Shows `count` on the app's icon, nothing for 0. iPadOS does it only where
    /// the person allows badges.
    #[cfg(target_os = "ios")]
    pub(super) fn badge(count: u32) {
        use objc2_user_notifications::UNUserNotificationCenter;
        let center = UNUserNotificationCenter::currentNotificationCenter();
        let count = isize::try_from(count).unwrap_or(0);
        center.setBadgeCount_withCompletionHandler(count, None);
    }

    /// Asks for badges too, once the person has allowed notifications.
    #[cfg(target_os = "ios")]
    pub(crate) fn allow_badge() {
        use objc2_user_notifications::{UNAuthorizationOptions, UNUserNotificationCenter};
        let center = UNUserNotificationCenter::currentNotificationCenter();
        center.requestAuthorizationWithOptions_completionHandler(
            UNAuthorizationOptions::Alert | UNAuthorizationOptions::Badge,
            &block2::RcBlock::new(|_, _| ()),
        );
    }

    #[cfg(not(target_os = "ios"))]
    pub(super) const fn badge(_: u32) {}
}

#[cfg(test)]
#[path = "remote_tests.rs"]
mod tests;
