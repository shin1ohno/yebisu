//! App adapter: consumes each connected effect once, never reconnects from a tap
//! (`away` keeps what is tapped after the connection is made anew).
use crate::{
    app::Smoke,
    notifications::{
        self, Context as TargetContext, Event, Failure, Policy, Route, Topic, Validity, Verdict,
    },
    terminal_view::TerminalView,
};
use chrono::Timelike;
use gpui::{Context, Pixels, SharedString, WindowInsets, px};
use sheprd_client::protocol::{AgentStatus, SemanticNotificationKind as Kind};
use std::{
    collections::{BTreeMap, VecDeque},
    sync::mpsc,
    time::{Duration, Instant},
};

/// How long the on-screen status line stays, like the toast's five seconds.
pub(crate) const STATUS_TTL: Duration = Duration::from_secs(5);

mod again;
mod away;

struct Posted {
    tag: String,
    target: TargetContext,
    received: Instant,
    /// The other agents that a joined one tells of, the newest last.
    with: Vec<TargetContext>,
}
pub(crate) struct Toast {
    tag: String,
    title: SharedString,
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
    /// The tags of the posted and kept "Agent finished", and the agents that
    /// each still tells of (`again`).
    finished: BTreeMap<String, Vec<String>>,
    away: away::Away,
    waiting: VecDeque<(Event, TargetContext)>,
    joins: Vec<outbox::Join>,
    chimes: notifications::Chimes,
    outbox: VecDeque<outbox::Post>,
    /// The system has a request of ours it did not answer yet.
    sending: bool,
    /// Every system notification handed over: tag and title.
    #[cfg(test)]
    pub(crate) sent: Vec<(String, String)>,
    /// The tags of those taken away again.
    #[cfg(test)]
    pub(crate) withdrawn: Vec<String>,
    pub(crate) badge: badge::Badge,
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
            finished: BTreeMap::new(),
            away: away::Away::default(),
            waiting: VecDeque::new(),
            joins: Vec::new(),
            chimes: notifications::Chimes::default(),
            outbox: VecDeque::new(),
            sending: false,
            #[cfg(test)]
            sent: Vec::new(),
            #[cfg(test)]
            withdrawn: Vec::new(),
            badge: badge::Badge::default(),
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
        // What waits for its delay is not on the screen yet: a look at
        // Control Centre does not end it.
        let now = Instant::now();
        self.waiting.retain(|(event, _)| event.received > now);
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
            // What waits for its delay is judged by the settings of its time.
            let mut held = std::mem::take(&mut self.waiting);
            held.retain(|(event, _)| {
                let delay = policy.delay(event.kind.into());
                !delay.is_zero() && delay == self.policy.delay(event.kind.into())
            });
            self.invalidate();
            self.waiting = held;
            self.policy = policy;
        }
    }
    /// Takes back what was told of `gone` targets, and nothing else: another
    /// agent's news, told or held, is as true as before. Where only the link
    /// was lost (`true`), what the system shows stays and can be tapped.
    fn revoke(&mut self, gone: &[(TargetContext, bool)]) {
        let (mut tags, mut closed) = (Vec::new(), Vec::new());
        for (target, _) in gone.iter().filter(|(_, lost)| !lost) {
            let who = again::who(target);
            for told in self.finished.values_mut() {
                told.retain(|known| *known != who);
            }
        }
        for mut posted in std::mem::take(&mut self.posted) {
            posted.pass_on(gone);
            match gone.iter().find(|(target, _)| *target == posted.target) {
                None => self.posted.push_back(posted),
                Some((_, lost)) => {
                    tags.push(posted.tag.clone());
                    if *lost {
                        closed.extend(self.away.keep(posted));
                    } else {
                        closed.push(posted.tag);
                    }
                }
            }
        }
        if self.toast.as_ref().is_some_and(|t| tags.contains(&t.tag)) {
            self.toast = None;
        }
        self.outbox.retain(|post| !tags.contains(&post.tag));
        if (self.sound_context.as_ref())
            .is_some_and(|target| gone.iter().any(|(gone, _)| gone == target))
        {
            self.sound_context = None;
            if let Some(sound) = &self.sound {
                sound.cancel();
            }
        }
        self.withdraw(closed);
        // A closed pane is no failure to draw over the terminal.
        self.note(format!("Notifications: {:?}", Failure::Stale));
    }
    /// Takes system notifications away: a tap on them would open nothing.
    pub(crate) fn withdraw(&mut self, tags: Vec<String>) {
        if tags.is_empty() {
            return;
        }
        #[cfg(target_os = "ios")]
        herdr_uikit::remove_notifications(&tags);
        #[cfg(test)]
        self.withdrawn.extend(tags);
        #[cfg(not(any(target_os = "ios", test)))]
        drop(tags);
    }
    pub fn invalidate(&mut self) {
        self.epoch = self.epoch.wrapping_add(1);
        self.toast = None;
        self.sound_context = None;
        self.waiting.clear();
        self.joins.clear();
        self.chimes = notifications::Chimes::default();
        self.outbox.clear();
        if let Some(sound) = &self.sound {
            sound.cancel();
        }
        let posted = self.posted.iter().map(|posted| posted.tag.clone());
        let tags = posted.chain(self.away_tags()).collect();
        self.withdraw(tags);
        self.posted.clear();
        self.finished.clear();
        self.away = away::Away::default();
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
    /// The target of the sound that plays, for tests in other modules.
    #[cfg(test)]
    pub(crate) fn sounds_for(&self) -> Option<&TargetContext> {
        self.sound_context.as_ref()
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
        let topic = Topic::from(event.kind);
        if !self.policy.wants(topic) {
            self.fail(Failure::Disabled);
            return;
        }
        let who = again::who(&target);
        let count = self.join(topic, target.herdr, &who, now);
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
            && !self.chimes.played_lately(&target, event.kind, now)
            && self.first_sound(topic, target.herdr)
        {
            if self.sound.is_none() {
                match notifications::sound::Service::start() {
                    Ok(service) => self.sound = Some(service),
                    Err(error) => self.fail_event(error),
                }
            }
            if let Some(service) = &self.sound {
                match service.submit(sound, self.policy.volume, current.clone()) {
                    Ok(()) => self.chimes.note(&target, event.kind, now),
                    Err(error) => self.fail_event(error),
                }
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
        let tag = if self.policy.route == Route::Toast {
            let tag = self.next_tag();
            self.toast = Some(Toast {
                tag: tag.clone(),
                title: topic.title(count).into(),
                kind: event.kind,
                expires: now + Duration::from_secs(5),
            });
            self.note("Notifications: foreground toast");
            tag
        } else {
            self.note("Notifications: OS submission pending");
            self.send(topic, target.herdr, count, current)
        };
        if self.posted.len() >= 64
            && let Some(old) = self.posted.pop_front()
        {
            self.finished.remove(&old.tag);
            self.withdraw(vec![old.tag]);
        }
        if event.kind == Kind::Finished {
            let all = self.joined(topic, target.herdr);
            self.finished.insert(tag.clone(), all);
        }
        let with = self.told_with(topic, &target);
        self.posted.push_back(Posted {
            tag,
            target,
            received: event.received,
            with,
        });
    }
    /// Posts news of `who`, an agent or a terminal of a Herdr 2 host, to the
    /// system without any host text; returns its tag.
    pub(crate) fn post_plain(&mut self, topic: Topic, who: &str) -> String {
        let herdr = crate::shell::HerdrKind::Herdr2;
        let count = self.join(topic, herdr, who, Instant::now());
        self.send(topic, herdr, count, std::sync::Arc::new(|| true))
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
            self.sending = false;
            if epoch != self.epoch {
                continue;
            }
            changed = true;
            match result {
                Ok(()) => self.note("Notifications: OS accepted request; display not confirmed"),
                Err(error) => self.fail(error),
            }
        }
        self.flush_outbox();
        // A sound that was cancelled, or whose target went, is no failure.
        if let Some(sound) = &self.sound
            && let Some(Err(error)) = sound.result()
            && error != Failure::Stale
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

    /// The person muted this agent (herdr-app #1601).
    fn notification_muted(&self, target: &TargetContext) -> bool {
        target.pane.as_ref().is_some_and(|pane| {
            let id = crate::shell::sidebar::AgentIdentity {
                host: target.host.clone(),
                kind: target.herdr,
                pane: pane.clone(),
            };
            self.shell.sidebar.is_agent_muted(&id, &target.boot)
        })
    }

    /// Whether a held event's agent does not wait for the person any more.
    /// The host's list may come a moment after its event.
    fn answered_while_held(&self, event: &Event, target: &TargetContext) -> bool {
        let delay = self.notifications.policy.delay(event.kind.into());
        if delay.is_zero() || Instant::now() + delay < event.received + Duration::from_secs(1) {
            return false;
        }
        let Some(pane) = &target.pane else {
            return false;
        };
        // An agent that is not listed any more has ended.
        self.notification_terminal(target)
            .and_then(|terminal| crate::board::snapshot(&terminal.live))
            .filter(|snapshot| snapshot.boot_id == target.boot)
            .is_some_and(|snapshot| {
                let mut agents = snapshot.agents.iter();
                !agents.any(|agent| {
                    agent.pane_id == *pane && agent.agent_status == AgentStatus::Blocked
                })
            })
    }

    /// The generation of the connection that `target`'s daemon has now, for
    /// an alert that was held while the connection was replaced.
    fn generation_now(&self, event: &Event, target: &TargetContext) -> u64 {
        if self.notifications.policy.delay(event.kind.into()).is_zero() {
            return target.generation;
        }
        self.notification_terminal(target)
            .filter(|terminal| {
                crate::board::snapshot(&terminal.live)
                    .is_some_and(|snapshot| snapshot.boot_id == target.boot)
            })
            .map_or(target.generation, |terminal| terminal.link.generation)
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
        let gone = self
            .notifications
            .sound_context
            .iter()
            .chain(self.notifications.posted.iter().map(|p| &p.target))
            .filter(|target| {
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
            })
            .map(|target| (target.clone(), self.link_is_lost(target)))
            .collect::<Vec<_>>();
        if !gone.is_empty() {
            self.notifications.revoke(&gone);
            cx.notify();
        }
        if self.withdraw_unfinished() {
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
            for mut event in terminal.live.notifications.pending.drain(..) {
                // The event counts from the end of its delay.
                event.received += self.notifications.policy.delay(event.kind.into());
                let target = event.context(host.clone(), herdr, generation);
                events.push((event, target));
            }
        }
        let mut changed = !events.is_empty();
        for pair in events {
            if !self
                .notifications
                .policy
                .delay(pair.0.kind.into())
                .is_zero()
                && (self.notifications.waiting.iter())
                    .any(|(event, target)| event.kind == pair.0.kind && *target == pair.1)
            {
                continue;
            }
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
        for (event, mut target) in std::mem::take(&mut self.notifications.waiting) {
            target.generation = self.generation_now(&event, &target);
            if self.answered_while_held(&event, &target) {
                continue;
            }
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
            if valid.is_ok() && event.kind == Kind::Finished && self.works_again(&target) {
                continue;
            }
            match valid {
                Ok(_) if self.notification_muted(&target) => {
                    self.notifications
                        .note("Notifications: this agent is muted");
                }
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
        self.open_tapped(Instant::now(), cx);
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
        let kept = !action
            && !self.input_modal()
            && self.notifications.policy.suppression(minute).is_none()
            && self.notifications.tap_away(tag, now);
        if kept {
            self.open_tapped(now, cx);
            return;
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
            if now.saturating_duration_since(recorded.received) > away::OPENS {
                return Err(Failure::Stale);
            }
            self.focus_notified(&recorded.target)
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
    /// Focuses the pane of `target` on its connection, and shows that host.
    fn focus_notified(&mut self, target: &TargetContext) -> Result<(), Failure> {
        let terminal = self
            .notification_terminal(target)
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
    }
}

pub(crate) mod badge;
mod outbox;
mod panel;
pub(crate) mod style;

#[cfg(test)]
mod again_tests;

#[cfg(test)]
mod held_tests;

#[cfg(test)]
mod issue_tests;

#[cfg(test)]
mod away_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
mod toast_width_tests;

#[cfg(all(test, target_os = "ios"))]
mod response_tests;

#[cfg(all(target_os = "ios", target_abi = "sim"))]
mod qa;
