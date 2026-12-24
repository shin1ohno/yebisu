//! App adapter: consumes each connected effect once, never reconnects from a tap.
use crate::{
    app::Smoke,
    notifications::{
        self, Context as TargetContext, Event, Failure, Policy, Route, Validity, Verdict,
    },
    terminal_view::TerminalView,
};
use chrono::Timelike;
use gpui::{Context, Pixels, SystemNotification, WindowInsets, px};
use sheprd_client::protocol::SemanticNotificationKind as Kind;
use std::{
    collections::VecDeque,
    sync::mpsc,
    time::{Duration, Instant},
};

/// How long the on-screen status line stays, like the toast's five seconds.
pub(crate) const STATUS_TTL: Duration = Duration::from_secs(5);

struct Posted {
    tag: String,
    target: TargetContext,
    received: Instant,
}
pub(crate) struct Toast {
    tag: String,
    title: &'static str,
    kind: Kind,
    expires: Instant,
}
pub(crate) struct State {
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    qa_step: u8,
    #[cfg(all(target_os = "ios", target_abi = "sim"))]
    qa_last_tag: Option<String>,
    pub authorization: notifications::Authorization,
    permission_busy: bool,
    permission_sender: mpsc::SyncSender<Result<notifications::Authorization, Failure>>,
    permissions: mpsc::Receiver<Result<notifications::Authorization, Failure>>,
    pub policy: Policy,
    pub active: bool,
    pub status: String,
    status_until: Option<Instant>,
    pub toast: Option<Toast>,
    posted: VecDeque<Posted>,
    waiting: VecDeque<(Event, TargetContext)>,
    sound: Option<notifications::sound::Service>,
    sound_context: Option<TargetContext>,
    session: String,
    sequence: u64,
    epoch: u64,
    results: mpsc::Receiver<(u64, Result<(), Failure>)>,
    sender: mpsc::SyncSender<(u64, Result<(), Failure>)>,
}
/// The local time as minutes after midnight, for Quiet hours.
pub(crate) fn minute() -> u16 {
    let now = chrono::Local::now();
    (now.hour() * 60 + now.minute()) as u16
}

/// Distance from the window's bottom edge for the toast and its status text: the
/// software keyboard's height while it is up, so the overlay is never covered.
pub(crate) fn overlay_bottom(insets: &WindowInsets) -> Pixels {
    let bottom = insets.ime.bottom;
    if bottom > px(0.) { bottom } else { px(0.) }
}

/// Whether the bottom-right overlay draws anything at all.
pub(crate) fn overlay_needed(toast: bool, status: &str, controls: bool) -> bool {
    toast || !status.is_empty() || controls
}

/// The predicate shared by the sound worker and the SDK display decision.
///
/// Contention on the inbox is not evidence the target changed: it is undecided
/// and keeps the last decided answer; only a decided mismatch revokes, for good.
pub(crate) fn display_predicate(
    active: std::sync::Arc<std::sync::atomic::AtomicBool>,
    policy: Policy,
    received: Instant,
    target: TargetContext,
    inbox: std::sync::Arc<std::sync::Mutex<crate::live::Live>>,
) -> std::sync::Arc<dyn Fn() -> bool + Send + Sync> {
    let validity = Validity::default();
    std::sync::Arc::new(move || {
        active.load(std::sync::atomic::Ordering::Acquire)
            && policy.suppression(minute()).is_none()
            && received.elapsed() < notifications::MAX_AGE
            && validity.observe(target.verdict(&inbox, &target.host, target.generation))
    })
}
impl Default for State {
    fn default() -> Self {
        let (sender, results) = mpsc::sync_channel(8);
        let (permission_sender, permissions) = mpsc::sync_channel(1);
        let session = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default()
            .to_string();
        Self {
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            qa_step: 0,
            #[cfg(all(target_os = "ios", target_abi = "sim"))]
            qa_last_tag: None,
            authorization: notifications::Authorization::Unknown,
            permission_busy: false,
            permission_sender,
            permissions,
            policy: Policy::default(),
            active: true,
            status: String::new(),
            status_until: None,
            toast: None,
            posted: VecDeque::new(),
            waiting: VecDeque::new(),
            sound: None,
            sound_context: None,
            session,
            sequence: 0,
            epoch: 0,
            results,
            sender,
        }
    }
}
impl State {
    pub fn pause_foreground(&mut self) {
        self.toast = None;
        self.waiting.clear();
        if let Some(sound) = &self.sound {
            sound.cancel();
        }
        self.sound_context = None;
    }
    pub fn permission(&mut self, request: bool) {
        if self.permission_busy {
            self.fail(Failure::Busy);
            return;
        }
        self.permission_busy = true;
        let sender = self.permission_sender.clone();
        #[cfg(target_os = "ios")]
        if request {
            herdr_uikit::request_notification_authorization(move |result| {
                if let Err(herdr_uikit::NotificationError::Native) = result {
                    let _ = sender.try_send(Err(Failure::Native));
                    return;
                }
                let sender = sender.clone();
                herdr_uikit::notification_authorization(move |state| {
                    let _ = sender.try_send(Ok(state.into()));
                });
            });
        } else {
            herdr_uikit::notification_authorization(move |state| {
                let _ = sender.try_send(Ok(state.into()));
            });
        }
        #[cfg(not(target_os = "ios"))]
        {
            let _ = request;
            let _ = sender.try_send(Err(Failure::Native));
        }
    }

    pub fn set_policy(&mut self, policy: Policy) {
        if self.policy != policy {
            self.invalidate();
            self.policy = policy;
        }
    }
    pub fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.toast = None;
        self.sound_context = None;
        self.waiting.clear();
        if let Some(sound) = &self.sound {
            sound.cancel();
        }
        #[cfg(target_os = "ios")]
        herdr_uikit::remove_notifications(
            &self
                .posted
                .iter()
                .map(|p| p.tag.clone())
                .collect::<Vec<_>>(),
        );
        self.posted.clear();
    }
    /// Records the latest outcome. The text stays in `status` (the notification
    /// settings page shows it), but the on-screen overlay shows it only for
    /// `STATUS_TTL`, like the toast, so it never lingers over the terminal.
    pub(crate) fn set_status(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.status_until = Some(Instant::now() + STATUS_TTL);
    }
    pub fn visible_status_at(&self, now: Instant) -> &str {
        if self.status_until.is_some_and(|until| now < until) {
            &self.status
        } else {
            ""
        }
    }
    pub fn visible_status(&self) -> &str {
        self.visible_status_at(Instant::now())
    }
    /// Records what is for the notification settings page only.
    fn note(&mut self, text: impl Into<String>) {
        self.status = text.into();
        self.status_until = None;
    }
    /// Shows why something the person did, or wants to be told of, failed. A
    /// notification they turned off is no failure (herdr-app #74, #430).
    fn fail(&mut self, error: Failure) {
        let text = format!("Notifications: {error:?}");
        match error {
            Failure::Disabled | Failure::Muted | Failure::QuietHours => self.note(text),
            _ => self.set_status(text),
        }
    }
    /// What became of a host's event: with Delivery Off, Mute or Quiet hours
    /// nothing about it is drawn, whatever went wrong.
    fn fail_event(&mut self, error: Failure) {
        if self.policy.route == Route::Off || self.policy.suppression(minute()).is_some() {
            self.note(format!("Notifications: {error:?}"));
        } else {
            self.fail(error);
        }
    }
    fn submit(
        &mut self,
        event: Event,
        target: TargetContext,
        active: std::sync::Arc<std::sync::atomic::AtomicBool>,
        inbox: std::sync::Arc<std::sync::Mutex<crate::live::Live>>,
        told: bool,
    ) {
        let now = Instant::now();
        if now.saturating_duration_since(event.received) >= notifications::MAX_AGE {
            self.fail_event(Failure::Stale);
            return;
        }
        if let Some(error) = self.policy.suppression(minute()) {
            self.fail(error);
            return;
        }
        if event.kind == Kind::Finished && !self.policy.finished {
            self.fail(Failure::Disabled);
            return;
        }
        let current = display_predicate(
            active,
            self.policy.clone(),
            event.received,
            target.clone(),
            inbox,
        );
        if self.active
            && self.policy.sound
            && let Some(sound) = event.sound
        {
            if self.sound.is_none() {
                match notifications::sound::Service::start() {
                    Ok(service) => self.sound = Some(service),
                    Err(error) => self.fail_event(error),
                }
            }
            if let Some(service) = &self.sound
                && let Err(error) = service.submit(sound, self.policy.volume, current.clone())
            {
                self.fail_event(error);
            }
            self.sound_context = Some(target.clone());
        }
        match self.policy.route {
            Route::Off => {
                self.fail(Failure::Disabled);
                return;
            }
            Route::Toast if !self.active => {
                self.fail(Failure::Inactive);
                return;
            }
            // The Inbox's banner names the agent (shell/inbox/banner.rs).
            Route::Toast if told => return,
            _ => {}
        }
        let Some(sequence) = self.sequence.checked_add(1) else {
            self.fail(Failure::Overflow);
            return;
        };
        self.sequence = sequence;
        let tag = format!("yebisu-{}-{sequence}", self.session);
        if self.posted.len() >= 64
            && let Some(old) = self.posted.pop_front()
        {
            #[cfg(target_os = "ios")]
            herdr_uikit::remove_notifications(&[old.tag]);
            #[cfg(not(target_os = "ios"))]
            let _ = old;
        }
        self.posted.push_back(Posted {
            tag: tag.clone(),
            target,
            received: event.received,
        });
        if self.policy.route == Route::Toast {
            self.toast = Some(Toast {
                tag,
                title: event.title(),
                kind: event.kind,
                expires: now + Duration::from_secs(5),
            });
            self.note("Notifications: foreground toast");
        } else {
            let notification = SystemNotification {
                tag: tag.into(),
                title: event.title().into(),
                body: "Open current status in yebisu".into(),
                actions: vec![],
            };
            let sender = self.sender.clone();
            let epoch = self.epoch;
            #[cfg(target_os = "ios")]
            herdr_uikit::post_notification_when(
                notification,
                move || current(),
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
            #[cfg(not(target_os = "ios"))]
            {
                let _ = notification;
                let _ = current;
                let _ = sender.try_send((epoch, Err(Failure::Native)));
            }
            self.note("Notifications: OS submission pending");
        }
    }
    /// Posts `title` to the system without any host text; returns its tag.
    pub(crate) fn post_plain(&mut self, title: &'static str) -> String {
        self.sequence = self.sequence.wrapping_add(1);
        let tag = format!("yebisu-{}-inbox-{}", self.session, self.sequence);
        let (sender, epoch) = (self.sender.clone(), self.epoch);
        #[cfg(target_os = "ios")]
        herdr_uikit::post_notification_when(
            SystemNotification {
                tag: tag.clone().into(),
                title: title.into(),
                body: "Open current status in yebisu".into(),
                actions: vec![],
            },
            || true,
            move |result| {
                let _ = sender.try_send((epoch, result.map_err(|_| Failure::Native)));
            },
        );
        #[cfg(not(target_os = "ios"))]
        {
            let _ = title;
            let _ = sender.try_send((epoch, Err(Failure::Native)));
        }
        tag
    }
    pub fn poll(&mut self) -> bool {
        let mut changed = false;
        while let Ok(result) = self.permissions.try_recv() {
            self.permission_busy = false;
            changed = true;
            match result {
                Ok(state) => {
                    self.authorization = state;
                    self.note(format!("Notification permission: {state:?}"));
                }
                // Asked on every activation: only the settings page tells.
                Err(error) => self.note(format!("Notifications: {error:?}")),
            }
        }
        while let Ok((epoch, result)) = self.results.try_recv() {
            if epoch != self.epoch {
                continue;
            }
            changed = true;
            match result {
                Ok(()) => self.note("Notifications: OS accepted request; display not confirmed"),
                Err(error) => self.fail(error),
            }
        }
        if let Some(sound) = &self.sound
            && let Some(Err(error)) = sound.result()
        {
            self.fail_event(error);
            changed = true;
        }
        if self
            .toast
            .as_ref()
            .is_some_and(|t| t.expires <= Instant::now())
        {
            self.toast = None;
            changed = true;
        }
        if self
            .status_until
            .is_some_and(|until| until <= Instant::now())
        {
            self.status_until = None;
            changed = true;
        }
        changed
    }
}
impl Drop for State {
    fn drop(&mut self) {
        self.invalidate();
    }
}

impl Smoke {
    fn notification_terminal(&self, target: &TargetContext) -> Option<&TerminalView> {
        self.board.terminals(&self.terminal).find(|terminal| {
            terminal.reconnect.target == target.host && terminal.herdr_kind() == target.herdr
        })
    }

    pub(crate) fn collect_notifications(&mut self, cx: &mut Context<Self>) {
        if let Some(error) = self.notifications.policy.suppression(minute())
            && (self.notifications.sound_context.is_some()
                || !self.notifications.posted.is_empty()
                || !self.notifications.waiting.is_empty())
        {
            self.notifications.invalidate();
            self.notifications.fail(error);
            cx.notify();
        }
        let invalidated = self
            .notifications
            .sound_context
            .iter()
            .chain(self.notifications.posted.iter().map(|p| &p.target))
            .any(|target| {
                let terminal = self.notification_terminal(target);
                // Lock contention or a transient projection is undecided, never
                // grounds to cancel a valid notification; it is re-checked next tick.
                terminal.is_none_or(|terminal| {
                    terminal.reconnect.suspended
                        || matches!(
                            target.verdict(
                                &terminal.link.inbox,
                                &terminal.reconnect.target,
                                terminal.link.generation,
                            ),
                            Verdict::Invalid(_)
                        )
                })
            });
        if invalidated {
            self.notifications.invalidate();
            self.notifications.fail_event(Failure::Stale);
            cx.notify();
        }
        let mut events = Vec::new();
        for terminal in self.board.terminals_mut(&mut self.terminal) {
            if let Some(error) = terminal.live.notifications.failure.take() {
                self.notifications.fail_event(error);
            }
            let host = terminal.reconnect.target.clone();
            let herdr = terminal.herdr_kind();
            let generation = terminal.link.generation;
            for event in terminal.live.notifications.pending.drain(..) {
                let target = event.context(host.clone(), herdr, generation);
                events.push((event, target));
            }
        }
        let mut changed = !events.is_empty();
        for pair in events {
            if self.notifications.waiting.len() >= notifications::LIMIT {
                self.notifications.waiting.pop_front();
                self.notifications.fail_event(Failure::Overflow);
            }
            self.notifications.waiting.push_back(pair);
        }
        // Every event is decided on its own: one that cannot be decided yet (reader
        // busy, projection in flux) stays queued without holding back events for
        // other hosts, and ages out as Stale.
        let mut kept = VecDeque::new();
        for (event, target) in std::mem::take(&mut self.notifications.waiting) {
            if event.received.elapsed() < Duration::from_secs(1) {
                kept.push_back((event, target));
                continue;
            }
            let terminal = self.notification_terminal(&target);
            let valid = match terminal {
                None => Err(Failure::Disconnected),
                Some(t) if t.reconnect.suspended => Err(Failure::Disconnected),
                Some(t) => {
                    match target.verdict(&t.link.inbox, &t.reconnect.target, t.link.generation) {
                        Verdict::Valid => {
                            Ok((t.link.notification_active.clone(), t.link.inbox.clone()))
                        }
                        Verdict::Invalid(error) => Err(error),
                        Verdict::Undecided if event.received.elapsed() < notifications::MAX_AGE => {
                            kept.push_back((event, target));
                            continue;
                        }
                        Verdict::Undecided => Err(Failure::Stale),
                    }
                }
            };
            changed = true;
            match valid {
                Ok((active, inbox)) => {
                    let told = matches!(event.kind, Kind::NeedsAttention | Kind::Finished)
                        && target.herdr == crate::shell::HerdrKind::Herdr1
                        && (target.pane.as_deref())
                            .is_some_and(|pane| self.inbox_tells_of(&target.host, pane));
                    self.notifications
                        .submit(event, target, active, inbox, told);
                }
                Err(error) => self.notifications.fail_event(error),
            }
        }
        self.notifications.waiting = kept;
        changed |= self.notifications.poll();
        if changed {
            cx.notify();
        }
    }
    pub(crate) fn open_notification(&mut self, tag: &str, action: bool, cx: &mut Context<Self>) {
        if !action && self.open_posted_banner(tag, cx) {
            return;
        }
        self.open_notification_at(tag, action, Instant::now(), minute(), cx);
    }
    fn open_notification_at(
        &mut self,
        tag: &str,
        action: bool,
        now: Instant,
        minute: u16,
        cx: &mut Context<Self>,
    ) {
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if std::env::var_os("YEBISU_P14_QA").is_some() {
            self.notifications.qa_last_tag = Some(tag.to_owned());
        }
        let index = self.notifications.posted.iter().position(|p| p.tag == tag);
        let posted = index.and_then(|i| self.notifications.posted.remove(i));
        self.notifications.toast = None;
        if self.input_modal() {
            self.notifications.fail(Failure::Busy);
            cx.notify();
            return;
        }
        let result = (|| {
            if action {
                return Err(Failure::InvalidTarget);
            }
            if let Some(error) = self.notifications.policy.suppression(minute) {
                return Err(error);
            }
            let recorded = posted.as_ref().ok_or(Failure::Stale)?;
            if now.saturating_duration_since(recorded.received) > Duration::from_secs(300) {
                return Err(Failure::Stale);
            }
            let target = recorded.target.clone();
            let terminal = self
                .notification_terminal(&target)
                .ok_or(Failure::Disconnected)?;
            if terminal.reconnect.suspended
                || !terminal
                    .link
                    .notification_active
                    .load(std::sync::atomic::Ordering::Acquire)
            {
                return Err(Failure::Disconnected);
            }
            let mut live = terminal.link.inbox.try_lock().map_err(|_| Failure::Busy)?;
            target.validate(&live, &terminal.reconnect.target, terminal.link.generation)?;
            let pane = target.pane.as_ref().ok_or(Failure::InvalidTarget)?;
            if terminal.navigating.is_some() {
                return Err(Failure::Busy);
            }
            // Validation and command enqueue share the current reader lock; no select_host redial.
            let handle = terminal.link.handle.as_ref().ok_or(Failure::Disconnected)?;
            let request = handle
                .focus_pane(&target.boot, pane)
                .map_err(|_| Failure::Native)?;
            let revision = live
                .snapshot
                .as_ref()
                .map(|s| s.revision)
                .ok_or(Failure::Incoherent)?;
            let navigation = crate::board::Navigation {
                boot: target.boot.clone(),
                revision,
                target: crate::board::Target::Agent(pane.clone()),
                request,
            };
            live.begin_navigation(Some(navigation.clone()));
            drop(live);
            self.select_host_kind(&target.host, target.herdr);
            self.terminal.input.detach();
            self.terminal.navigating = Some(navigation);
            self.show_only_terminal();
            Ok(())
        })();
        if let Err(error) = result {
            // A transient refusal (reader busy, navigation pending) must not spend
            // the single-use tag; every other refusal does. A refused tap never
            // closes the terminal the user is working in.
            if error == Failure::Busy
                && let (Some(i), Some(posted)) = (index, posted)
            {
                let at = i.min(self.notifications.posted.len());
                self.notifications.posted.insert(at, posted);
            }
            self.notifications.fail(error);
        }
        cx.notify();
    }
}

mod panel;
pub(crate) mod style;

#[cfg(test)]
mod issue_tests;

#[cfg(test)]
mod tests;

#[cfg(test)]
mod toast_width_tests;

#[cfg(all(test, target_os = "ios"))]
mod response_tests;

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod qa;
