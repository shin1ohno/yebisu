//! One reader per connection; reconnect replaces all mailboxes before starting.
use crate::{
    input_target::{Backlog, Reach, Refusals, Target},
    live::Live,
    terminal::InputTarget,
};
use sheprd_client::{Client, ClientEvent, ClientHandle, SendError, protocol::ClientPaneInputEvent};
use std::sync::{
    Arc, Mutex, OnceLock, PoisonError, TryLockError,
    atomic::{AtomicBool, AtomicU64, Ordering},
};
use std::thread::JoinHandle;

/// The next connection generation. One counter for every view of every
/// host, so no two connections of the process share a generation: a key
/// copy, a navigation or a callback of one never matches another's
/// (host_settings/authority.rs binds and retires by host and generation).
static NEXT_GENERATION: AtomicU64 = AtomicU64::new(1);

fn next_generation() -> u64 {
    NEXT_GENERATION.fetch_add(1, Ordering::Relaxed)
}

pub(crate) struct Link {
    pub notification_active: Arc<AtomicBool>,
    pub generation: u64,
    pub stop_reason: Arc<OnceLock<sheprd_client::VersionMismatch>>,
    pub reader: Option<JoinHandle<()>>,
    retired_readers: Vec<JoinHandle<()>>,
    #[cfg(test)]
    pub before_dial: Option<Box<dyn FnOnce()>>,
    pub inbox: Arc<Mutex<Live>>,
    /// The inbox's `Live::published_epoch`; replaced with it on every pause.
    published_epoch: Arc<AtomicU64>,
    /// The inbox's `Live::published_reach`, likewise.
    published_reach: Arc<Mutex<Reach>>,
    backlog: Backlog,
    /// Input accepted by `send_to` that could not be sent after all.
    pub refused: Refusals,
    /// A dial was allowed and has not ended.
    dialing: bool,
    pub drained: Arc<AtomicBool>,
    pub handle: Option<ClientHandle>,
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
            stop_reason: live.version_mismatch.clone(),
            published_epoch: live.published_epoch.clone(),
            published_reach: live.published_reach.clone(),
            backlog: Backlog::default(),
            refused: Refusals::default(),
            dialing: false,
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
        self.refuse_backlog();
        self.dialing = false;
        self.generation = next_generation();
        let mut live = Live::default();
        live.version_mismatch = self.stop_reason.clone();
        self.published_epoch = live.published_epoch.clone();
        self.published_reach = live.published_reach.clone();
        live.status = "Connecting…".into();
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
        let generation = self.reset();
        self.dialing = true;
        Some(generation)
    }
    pub fn install(&mut self, generation: u64, result: crate::Result<Client>) {
        if generation != self.generation {
            if let Ok(client) = result {
                client.handle.disconnect();
            }
            return;
        }
        self.dialing = false;
        match result {
            Err(e) => self.startup_failed(e.to_string()),
            Ok(client) => {
                self.handle = Some(client.handle);
                let inbox = self.inbox.clone();
                let drained = self.drained.clone();
                let notification_active = self.notification_active.clone();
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
        if !live.dirty {
            return None;
        }
        live.dirty = false;
        let clipboard = std::mem::take(&mut live.clipboard);
        let notifications = std::mem::take(&mut live.notifications.pending);
        let failure = live.notifications.failure.take();
        let mut result = live.clone();
        result.notifications.pending = notifications;
        result.notifications.failure = failure;
        result.clipboard = clipboard;
        Some(result)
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

// replaced by input port
/// P4 input queue: a bounded FIFO tied to a boot and Pane/Popup, never replayed.
#[allow(dead_code)]
pub(crate) struct HeldInput {
    pub boot: String,
    pub target: InputTarget,
    fifo: std::collections::VecDeque<ClientPaneInputEvent>,
}
#[allow(dead_code)]
impl HeldInput {
    pub fn new(boot: String, target: InputTarget) -> Self {
        Self {
            boot,
            target,
            fifo: Default::default(),
        }
    }
    pub fn push(&mut self, event: ClientPaneInputEvent) -> bool {
        if self.fifo.len() >= 64 {
            return false;
        }
        self.fifo.push_back(event);
        true
    }
    pub fn is_empty(&self) -> bool {
        self.fifo.is_empty()
    }
    pub fn pop(&mut self, boot: &str, target: &InputTarget) -> Option<ClientPaneInputEvent> {
        if self.boot != boot || &self.target != target {
            self.fifo.clear();
            return None;
        }
        self.fifo.pop_front()
    }
}

impl Link {
    /// Hands `event` to `target` if this connection has that terminal, shown
    /// or not: the wire names the pane. What the connection has no room for
    /// yet stays in order here (`pump`).
    ///
    /// The reader can hold the mailbox. Input must not wait for it, or a
    /// request sent meanwhile would overtake it on the ordered writer
    /// (P13 D5); the newest state the reader completed answers instead.
    pub(crate) fn send_to(
        &mut self,
        target: &Target,
        event: ClientPaneInputEvent,
    ) -> crate::Result<()> {
        if self.handle.is_none() || !self.reaches(target) {
            return Err(crate::Error::InputGone);
        }
        if !self.backlog.push(target, event) {
            return Err(crate::Error::InputQueue);
        }
        self.pump();
        Ok(())
    }

    /// Sends what waits, as far as the connection has room for it.
    pub(crate) fn pump(&mut self) {
        while let Some(batch) = self.backlog.front() {
            let sent = match &self.handle {
                Some(handle) if self.reaches(&batch.target) => {
                    let (boot, events) = (&batch.target.boot, batch.events.iter().cloned());
                    match &batch.target.target {
                        InputTarget::Pane(id) => handle.send_input(boot, id, events),
                        InputTarget::Popup(id) => handle.send_popup_input(boot, id, events),
                    }
                }
                _ => Err(SendError::Disconnected),
            };
            match sent {
                Ok(()) => drop(self.backlog.pop()),
                Err(SendError::Full) => return,
                Err(_) => self.refuse_front(),
            }
        }
    }

    fn refuse_front(&mut self) {
        for event in self.backlog.pop().into_iter().flat_map(|b| b.events) {
            if crate::input_target::typed(&event) {
                self.refused.note(yebisu_input::Why::TerminalGone);
            }
        }
    }
    fn refuse_backlog(&mut self) {
        while self.backlog.front().is_some() {
            self.refuse_front();
        }
    }

    fn reaches(&self, target: &Target) -> bool {
        target.generation == self.generation
            && match self.inbox.try_lock() {
                Ok(live) => Reach::of(&live).holds(target),
                Err(TryLockError::WouldBlock) => self
                    .published_reach
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .holds(target),
                Err(TryLockError::Poisoned(_)) => false,
            }
    }

    /// A dial or a connection whose reader still runs.
    pub(crate) fn coming(&self) -> bool {
        self.dialing || (self.handle.is_some() && !self.drained.load(Ordering::Acquire))
    }

    // replaced by input port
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
        event: ClientPaneInputEvent,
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
            InputTarget::Pane(id) => handle.send_input(&destination.boot, id, [event]),
            InputTarget::Popup(id) => handle.send_popup_input(&destination.boot, id, [event]),
        }
        .map_err(|e| crate::Error::Ssh(e.to_string()))
    }

    /// Wheel input for `pane`, which need not be the focused pane. The
    /// focused `destination` proves the connection, boot and epoch exactly as
    /// `send_verified` does; the pane must be in the same published surface.
    pub(crate) fn send_wheel(
        &self,
        destination: &crate::terminal_input::Destination,
        pane: &InputTarget,
        events: Vec<ClientPaneInputEvent>,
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
                    InputTarget::Pane(id) => live
                        .surface
                        .as_ref()
                        .is_some_and(|surface| surface.panes.iter().any(|p| &p.pane_id == id)),
                    InputTarget::Popup(_) => pane == &destination.target,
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
            InputTarget::Pane(id) => handle.send_input(&destination.boot, id, events),
            InputTarget::Popup(id) => handle.send_popup_input(&destination.boot, id, events),
        }
        .map_err(|e| crate::Error::Ssh(e.to_string()))
    }
}
