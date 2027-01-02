//! One reader per connection; reconnect replaces all mailboxes before starting.
use crate::live::Live;
use sheprd_client::{Client, ClientEvent, ClientHandle};
use std::sync::{
    Arc, Mutex, OnceLock, TryLockError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::JoinHandle;

pub(crate) mod escape;
/// The status of a link until its first event.
pub(crate) const CONNECTING: &str = "Connecting…";

/// The next connection generation. One counter for every view of every
/// host, so no two connections of the process share a generation: a key
/// copy, a navigation or a callback of one never matches another's
/// (host_settings/authority.rs binds and retires by host and generation).
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

fn trust_now() -> Option<u64> {
    let revisions = crate::host_settings::authority::owner().revisions();
    revisions.ok().map(|(_, trust)| trust)
}

pub(crate) struct Link {
    pub notification_active: Arc<AtomicBool>,
    pub generation: u64,
    /// The trust revision before this connection was dialed: the pins it is
    /// checked against are those or newer ones. `None`: unknown.
    pub trust: Option<u64>,
    pub stop_reason: Arc<OnceLock<sheprd_client::VersionMismatch>>,
    pub reader: Option<JoinHandle<()>>,
    retired_readers: Vec<JoinHandle<()>>,
    #[cfg(test)]
    pub before_dial: Option<Box<dyn FnOnce()>>,
    pub inbox: Arc<Mutex<Live>>,
    /// The inbox's `Live::published_epoch`; replaced with it on every pause.
    published_epoch: Arc<AtomicU64>,
    pub drained: Arc<AtomicBool>,
    pub handle: Option<ClientHandle>,
    /// Tells the window that draws this link of new output.
    pub(crate) output: Arc<crate::output_wake::Output>,
    /// `check_liveness` calls that reached a handle.
    #[cfg(all(test, not(target_os = "ios")))]
    pub liveness_checks: u32,
}
impl Default for Link {
    fn default() -> Self {
        let live = Live::default();
        Self {
            notification_active: Arc::new(AtomicBool::new(true)),
            generation: 0,
            trust: trust_now(),
            stop_reason: live.version_mismatch.clone(),
            published_epoch: live.published_epoch.clone(),
            output: live.output.clone(),
            reader: None,
            retired_readers: Vec::new(),
            #[cfg(test)]
            before_dial: None,
            inbox: Arc::new(Mutex::new(live)),
            drained: Arc::default(),
            handle: None,
            #[cfg(all(test, not(target_os = "ios")))]
            liveness_checks: 0,
        }
    }
}
impl Link {
    pub fn reset(&mut self) -> u64 {
        self.pause()
    }
    /// A core connection belongs to a different protocol stop-state domain.
    /// Retired Herdr 1 readers keep their own Arc; never clear or reuse it here.
    pub fn reset_for_core(&mut self) -> u64 {
        self.stop_reason = Arc::new(OnceLock::new());
        self.pause()
    }
    /// `drained` is set just before the reader returns, so a test that waits on
    /// it alone can still race `prepare_connection`, which refuses to dial while
    /// a retired reader is unfinished.
    #[cfg(test)]
    pub fn retired_readers_finished(&self) -> bool {
        self.retired_readers
            .iter()
            .all(|reader| reader.is_finished())
    }
    /// Invalidate callbacks and payloads without losing the reader's stop reason.
    pub fn pause(&mut self) -> u64 {
        self.notification_active.store(false, Ordering::Release);
        self.notification_active = Arc::new(AtomicBool::new(true));
        if let Some(handle) = self.handle.take() {
            handle.disconnect();
        }
        if let Some(reader) = self.reader.take() {
            self.retired_readers.push(reader);
        } // Never join on the UI thread.
        self.generation = next_generation();
        self.trust = trust_now();
        let mut live = Live::default();
        live.version_mismatch = self.stop_reason.clone();
        live.output = self.output.clone();
        self.published_epoch = live.published_epoch.clone();
        live.status = CONNECTING.into();
        live.dirty = true;
        self.inbox = Arc::new(Mutex::new(live));
        self.drained = Arc::new(AtomicBool::new(false));
        self.generation
    }
    /// Dial permission and stop retention are one contract. Once a reader has
    /// finished, no further writes to its shared stop reason are possible.
    pub fn prepare_connection(&mut self) -> Option<u64> {
        if self.handle.is_some() || self.reader.is_some() {
            self.pause();
        }
        #[cfg(test)]
        if let Some(inject) = self.before_dial.take() {
            inject();
        }
        self.retired_readers.retain(|reader| !reader.is_finished());
        if !self.retired_readers.is_empty() || self.stop_reason.get().is_some() {
            return None;
        }
        crate::diagnostics::record("connecting");
        Some(self.reset())
    }
    pub fn install(&mut self, generation: u64, result: crate::Result<Client>) {
        if generation != self.generation {
            if let Ok(client) = result {
                client.handle.disconnect();
            }
            return;
        }
        match result {
            Err(e) => self.startup_failed(e.to_string()),
            Ok(client) => {
                self.handle = Some(client.handle);
                let inbox = self.inbox.clone();
                let drained = self.drained.clone();
                let notification_active = self.notification_active.clone();
                let output = self.output.clone();
                match std::thread::Builder::new()
                    .name("yebisu-events".into())
                    .spawn(move || {
                        while let Ok(event) = client.events.recv() {
                            if matches!(
                                &event,
                                ClientEvent::Disconnected { .. } | ClientEvent::VersionMismatch(_)
                            ) {
                                notification_active.store(false, Ordering::Release);
                            }
                            if let Ok(mut live) = inbox.lock() {
                                live.apply(event);
                            }
                            output.stored();
                        }
                        drained.store(true, Ordering::Release);
                        notification_active.store(false, Ordering::Release);
                    }) {
                    Ok(reader) => self.reader = Some(reader),
                    Err(e) => {
                        if let Some(handle) = self.handle.take() {
                            handle.disconnect();
                        }
                        self.startup_failed(e.to_string());
                    }
                }
            }
        }
    }
    fn startup_failed(&self, reason: String) {
        self.notification_active.store(false, Ordering::Release);
        crate::diagnostics::record("connection_error");
        if let Ok(mut live) = self.inbox.lock() {
            live.apply(ClientEvent::Disconnected { reason, ssh: None });
        }
        self.drained.store(true, Ordering::Release);
    }
    pub fn take_update(&self) -> Option<Live> {
        let mut live = self.inbox.try_lock().ok()?;
        if let Some(reason) = self.stop_reason.get() {
            let status = format!("Version mismatch: {reason:?}");
            if live.status != status {
                live.status = status;
                live.dirty = true;
            }
        }
        live.dirty |= live.hide_held_cursor(std::time::Instant::now());
        if !live.dirty {
            return None;
        }
        live.dirty = false;
        let clipboard = std::mem::take(&mut live.clipboard);
        let clipboard_asks = std::mem::take(&mut live.clipboard_asks);
        let notifications = std::mem::take(&mut live.notifications.pending);
        let failure = live.notifications.failure.take();
        let mut result = live.clone();
        result.notifications.pending = notifications;
        result.notifications.failure = failure;
        result.clipboard = clipboard;
        result.clipboard_asks = clipboard_asks;
        Some(result)
    }
    /// Drops the copies nobody took yet; false while the reader holds the
    /// mailbox.
    pub fn drop_copies(&self) -> bool {
        let Ok(mut live) = self.inbox.try_lock() else {
            return false;
        };
        live.drop_clipboard();
        true
    }
    /// Drops the requests for the clipboard nobody took yet, as `drop_copies`.
    pub fn drop_asks(&self) -> bool {
        let Ok(mut live) = self.inbox.try_lock() else {
            return false;
        };
        live.clipboard_asks.clear();
        true
    }
    pub fn current(&self, generation: u64) -> bool {
        self.generation == generation
    }
    /// Has the host prove the link alive (`ClientHandle::check_liveness`):
    /// the fork pings it now and ends the link when no answer comes within
    /// its liveness timeout; `core_redial` then dials it as any link that
    /// ended on its own. Nothing without a handle.
    pub fn check_liveness(&mut self) {
        if let Some(handle) = &self.handle {
            handle.check_liveness();
            #[cfg(all(test, not(target_os = "ios")))]
            {
                self.liveness_checks += 1;
            }
        }
    }
}
impl Drop for Link {
    fn drop(&mut self) {
        self.notification_active.store(false, Ordering::Release);
        if let Some(handle) = &self.handle {
            handle.disconnect();
        }
    }
}

/// Adds the typed text `next` to `last`, so that a fast run of letters waits as
/// one event. A control character stays its own event: programs read a Return
/// inside a run of text as a pasted line break.
pub(crate) fn join_typed(
    last: &mut sheprd_client::protocol::ClientPaneInputEvent,
    next: &sheprd_client::protocol::ClientPaneInputEvent,
) -> bool {
    use sheprd_client::protocol::ClientPaneInputEvent::TextCommit;
    let (TextCommit(last), TextCommit(next)) = (last, next) else {
        return false;
    };
    let plain = |text: &str| !text.contains(char::is_control);
    let joins = plain(last) && plain(next);
    if joins {
        last.push_str(next);
    }
    joins
}

/// The most events, and the most bytes of typed text, a `HeldInput` keeps.
const HELD_EVENTS: usize = 64;
pub(crate) const HELD_TEXT: usize = 16 * 1024;

/// P4 input queue: a bounded FIFO tied to a boot and Pane/Popup, never replayed.
/// Text typed in a row shares one slot, so a snippet that a text expander or
/// dictation types one character at a time does not use up the slots.
#[allow(dead_code)]
pub(crate) struct HeldInput {
    pub boot: String,
    pub target: crate::terminal::InputTarget,
    fifo: std::collections::VecDeque<sheprd_client::protocol::ClientPaneInputEvent>,
    /// Something was refused, so nothing more is taken until what waits has
    /// left: a Return after a hole in the text would run another command.
    refused: bool,
}
#[allow(dead_code)]
impl HeldInput {
    pub fn new(boot: String, target: crate::terminal::InputTarget) -> Self {
        Self {
            boot,
            target,
            fifo: Default::default(),
            refused: false,
        }
    }
    pub fn push(&mut self, event: sheprd_client::protocol::ClientPaneInputEvent) -> bool {
        self.refused = (self.refused && !self.fifo.is_empty()) || !self.hold(event);
        !self.refused
    }
    /// Holds every event of `run`, which its maker bounds, or none when
    /// something waits already.
    pub fn push_run(
        &mut self,
        run: impl IntoIterator<Item = sheprd_client::protocol::ClientPaneInputEvent>,
    ) -> bool {
        if !self.fifo.is_empty() {
            return false;
        }
        self.refused = false;
        self.fifo.extend(run);
        true
    }
    fn hold(&mut self, event: sheprd_client::protocol::ClientPaneInputEvent) -> bool {
        use sheprd_client::protocol::ClientPaneInputEvent::TextCommit;
        if let TextCommit(text) = &event {
            let held: usize = self
                .fifo
                .iter()
                .map(|event| match event {
                    TextCommit(text) => text.len(),
                    _ => 0,
                })
                .sum();
            if held > 0 && held + text.len() > HELD_TEXT {
                return false;
            }
        }
        if self
            .fifo
            .back_mut()
            .is_some_and(|last| join_typed(last, &event))
        {
            return true;
        }
        if self.fifo.len() >= HELD_EVENTS {
            return false;
        }
        self.fifo.push_back(event);
        true
    }
    /// Puts back the event `pop` just gave, which the connection had no room
    /// for. It is still the oldest.
    pub fn put_back(&mut self, event: sheprd_client::protocol::ClientPaneInputEvent) {
        self.fifo.push_front(event);
    }
    pub fn is_empty(&self) -> bool {
        self.fifo.is_empty()
    }
    pub fn pop(
        &mut self,
        boot: &str,
        target: &crate::terminal::InputTarget,
    ) -> Option<sheprd_client::protocol::ClientPaneInputEvent> {
        if self.boot != boot || &self.target != target {
            self.fifo.clear();
            return None;
        }
        self.fifo.pop_front()
    }
}

impl Link {
    /// Recheck the reader's state at enqueue time, not only a UI polling copy.
    ///
    /// When the reader is publishing, the mailbox is busy. Input must not wait
    /// for it: a request sent meanwhile goes straight to the ordered writer
    /// and would overtake the input (P13 D5). `Live::apply` advances
    /// `input_epoch` and publishes it whenever the destination changes, so an
    /// equal published epoch means the newest completed publication still has
    /// this destination. Sending then orders the input before the publication
    /// in progress, exactly as winning the `try_lock` an instant earlier would.
    pub(crate) fn send_verified(
        &self,
        destination: &crate::terminal_input::Destination,
        event: sheprd_client::protocol::ClientPaneInputEvent,
    ) -> crate::Result<()> {
        let changed = || {
            Err(crate::Error::Ssh(
                "Input target changed; input discarded".into(),
            ))
        };
        let _live = match self.inbox.try_lock() {
            Ok(live) => {
                if crate::terminal_input::destination(&live, self.generation).as_ref()
                    != Some(destination)
                {
                    return changed();
                }
                Some(live)
            }
            Err(TryLockError::WouldBlock) => {
                if destination.generation != self.generation
                    || self.published_epoch.load(Ordering::Acquire) != destination.epoch
                {
                    return changed();
                }
                None
            }
            Err(TryLockError::Poisoned(_)) => {
                return Err(crate::Error::Ssh(
                    "Input state busy; input discarded".into(),
                ));
            }
        };
        let handle = self
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected; input discarded".into()))?;
        match &destination.target {
            crate::terminal::InputTarget::Pane(id) => {
                handle.send_input(&destination.boot, id, [event])
            }
            crate::terminal::InputTarget::Popup(id) => {
                handle.send_popup_input(&destination.boot, id, [event])
            }
        }
        .map_err(|error| match error {
            sheprd_client::Error::Full => crate::Error::InputQueueFull,
            error => crate::Error::Ssh(error.to_string()),
        })
    }

    /// Wheel input for `pane`, which need not be the focused pane. The
    /// focused `destination` proves the connection, boot and epoch exactly as
    /// `send_verified` does; the pane must be in the same published surface.
    pub(crate) fn send_wheel(
        &self,
        destination: &crate::terminal_input::Destination,
        pane: &crate::terminal::InputTarget,
        events: Vec<sheprd_client::protocol::ClientPaneInputEvent>,
    ) -> crate::Result<()> {
        let changed = || {
            Err(crate::Error::Ssh(
                "Input target changed; input discarded".into(),
            ))
        };
        let _live = match self.inbox.try_lock() {
            Ok(live) => {
                if crate::terminal_input::destination(&live, self.generation).as_ref()
                    != Some(destination)
                {
                    return changed();
                }
                let listed = match pane {
                    crate::terminal::InputTarget::Pane(id) => live
                        .surface
                        .as_ref()
                        .is_some_and(|surface| surface.panes.iter().any(|p| &p.pane_id == id)),
                    crate::terminal::InputTarget::Popup(_) => pane == &destination.target,
                };
                if !listed {
                    return changed();
                }
                Some(live)
            }
            Err(TryLockError::WouldBlock) => {
                if destination.generation != self.generation
                    || self.published_epoch.load(Ordering::Acquire) != destination.epoch
                {
                    return changed();
                }
                None
            }
            Err(TryLockError::Poisoned(_)) => {
                return Err(crate::Error::Ssh(
                    "Input state busy; input discarded".into(),
                ));
            }
        };
        let handle = self
            .handle
            .as_ref()
            .ok_or_else(|| crate::Error::Ssh("Disconnected; input discarded".into()))?;
        match pane {
            crate::terminal::InputTarget::Pane(id) => {
                handle.send_input(&destination.boot, id, events)
            }
            crate::terminal::InputTarget::Popup(id) => {
                handle.send_popup_input(&destination.boot, id, events)
            }
        }
        .map_err(|e| crate::Error::Ssh(e.to_string()))
    }
}
