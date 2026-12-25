//! Consumer ownership correlation. This does not establish OS input cancellation.
use crate::{app::Smoke, terminal_input::Destination};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Owner {
    host: String,
    generation: u64,
    selection: u64,
    revision: u64,
    destination: Option<Destination>,
    open: bool,
    suspended: bool,
    core: bool,
    palette: Option<u64>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Ticket {
    pub serial: u64,
    owner: Owner,
    retired: u64,
}

impl Ticket {
    pub(crate) fn local_palette(&self) -> bool {
        self.owner.palette.is_some()
    }
}

#[derive(Default)]
pub(crate) struct Retirement {
    depth: usize,
    serial: u64,
    pending: Option<Ticket>,
    prepared: Option<Ticket>,
    pub reason: Option<&'static str>,
    /// Requests a host test's native side would have received.
    #[cfg(test)]
    pub requests: usize,
    #[cfg(target_os = "ios")]
    pub native: Option<crate::native_retirement::Binding>,
    #[cfg(target_os = "ios")]
    pub receipt: Option<herdr_uikit::NativeRetirementRequest>,
    #[cfg(target_os = "ios")]
    pub key: Option<herdr_uikit::RequestKey>,
}

impl Smoke {
    #[cfg(target_os = "ios")]
    pub(crate) fn retirement_owner_current(&self) -> bool {
        self.retirement
            .pending
            .as_ref()
            .is_some_and(|ticket| self.text_retirement_matches(ticket))
    }

    pub(crate) fn cancel_text_retirement(&mut self) {
        self.retirement.pending = None;
        self.retirement.prepared = None;
        self.retirement.reason = Some("Text input paused · retirement owner cancelled");
    }

    fn retirement_owner(&self, local_palette: bool) -> Owner {
        Owner {
            host: self.terminal.reconnect.target.clone(),
            generation: self.terminal.link.generation,
            selection: self.board.selection,
            revision: self.terminal.input.retirement_revision(),
            destination: self.terminal.input.destination.clone(),
            open: self.terminal.open,
            suspended: self.terminal.reconnect.suspended,
            core: self.terminal.core_mode,
            palette: local_palette
                .then(|| self.local_palette_retirement())
                .flatten(),
        }
    }

    /// Whether the retirement's owner, the terminal or the palette over it,
    /// has the window focus. The SDK fences the old client before it asks to
    /// prepare, so a request that prepare must decline for focus leaves the
    /// window without a live text client, and no field can raise the keyboard.
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn retirement_owner_focused(
        &self,
        local_palette: bool,
        window: &gpui::Window,
    ) -> bool {
        if local_palette {
            self.actions
                .palette
                .session
                .as_ref()
                .is_some_and(|session| session.focus.is_focused(window))
        } else {
            self.terminal_focus.is_focused(window)
        }
    }

    /// Batch nested host/connect operations into one request for their final owner.
    /// No timer retries: a refused native entry stays fenced until another explicit
    /// transition. In particular, native key/text callbacks cannot be recovered by
    /// scheduling their input for later delivery.
    pub(crate) fn input_transition<R>(&mut self, change: impl FnOnce(&mut Self) -> R) -> R {
        self.retirement.depth += 1;
        let result = change(self);
        self.retirement.depth -= 1;
        if self.retirement.depth == 0 {
            self.request_text_retirement();
        }
        result
    }

    /// A discard fence just dropped text or marked text that UIKit typed.
    /// Without another request a refused retirement would leave the software
    /// keyboard, which sends no key release, typing into the fence for good.
    /// The dropped text is not kept, and one request follows one callback, so
    /// a refusal never repeats by itself.
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn retire_after_dropped_text(&mut self) {
        let input = &self.terminal.input;
        if input.requires_gesture()
            && input.held_until_tap().is_none()
            && input.destination.is_some()
        {
            self.request_text_retirement();
        }
    }

    #[cfg(not(target_os = "ios"))]
    pub(crate) fn request_text_retirement(&mut self) {
        // The search panel's field holds first responder until
        // `InputRestored`; the next transition after it submits.
        if self.native_field_open() && self.local_palette_retirement().is_none() {
            return;
        }
        if self.terminal.input.requires_gesture() {
            #[cfg(test)]
            {
                self.retirement.requests += 1;
            }
            self.retirement.reason = Some("Text input paused · native retirement unavailable");
        }
    }

    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn begin_text_retirement(&mut self, retired: u64) -> Option<Ticket> {
        let local_palette = self.local_palette_retirement().is_some();
        if !self.terminal.input.requires_gesture()
            || !self.terminal.open
            || self.terminal.reconnect.suspended
            || (!local_palette && !self.terminal.live.connected && !self.terminal.needs_focus)
        {
            return None;
        }
        let Some(serial) = self.retirement.serial.checked_add(1) else {
            self.retirement.reason = Some("Text input paused · retirement identity exhausted");
            return None;
        };
        let ticket = Ticket {
            serial,
            owner: self.retirement_owner(local_palette),
            retired,
        };
        self.retirement.serial = serial;
        self.retirement.pending = Some(ticket.clone());
        self.retirement.prepared = None;
        self.retirement.reason = Some("Text input paused · retiring previous composition");
        Some(ticket)
    }

    /// Prepare does not acknowledge a discard or open the input gate.
    pub(crate) fn prepare_text_retirement(&mut self, ticket: &Ticket) -> bool {
        if !self.text_retirement_matches(ticket) {
            self.refuse_text_retirement(ticket, "Text input paused · retirement owner changed");
            return false;
        }
        self.retirement.prepared = Some(ticket.clone());
        true
    }

    pub(crate) fn text_retirement_matches(&self, ticket: &Ticket) -> bool {
        self.retirement.pending.as_ref() == Some(ticket)
            && ticket.owner == self.retirement_owner(ticket.local_palette())
    }

    /// The native adapter must first verify the full request key, current
    /// successor origin and actual responder acquisition. No ID arithmetic.
    pub(crate) fn acknowledge_text_retirement(&mut self, ticket: &Ticket) -> bool {
        if !self.text_retirement_matches(ticket)
            || self.retirement.prepared.as_ref() != Some(ticket)
        {
            self.refuse_text_retirement(ticket, "Text input paused · retirement owner changed");
            return false;
        }
        self.retirement.pending = None;
        self.retirement.prepared = None;
        if ticket.local_palette() {
            let Some(session) = self.actions.palette.session.as_ref() else {
                return false;
            };
            session
                .native_ready
                .store(true, std::sync::atomic::Ordering::Release);
            self.actions.palette.retiring = None;
            return true;
        }
        let accepted = self
            .terminal
            .input
            .acknowledge_retirement(ticket.owner.revision);
        if accepted {
            self.retirement.reason = None;
        }
        accepted
    }

    /// Historical controlled boundary used only by host adapter fixtures.
    /// Production uses the SDK's full origins and two-stage completion.
    #[cfg(test)]
    pub(crate) fn complete_text_retirement(
        &mut self,
        ticket: &Ticket,
        retired: u64,
        replacement: u64,
    ) -> bool {
        if self.retirement.pending.as_ref() != Some(ticket) {
            return false;
        }
        if ticket.owner != self.retirement_owner(ticket.local_palette())
            || ticket.retired != retired
            || retired.checked_add(1) != Some(replacement)
        {
            self.refuse_text_retirement(ticket, "Text input paused · retirement owner changed");
            return false;
        }
        self.prepare_text_retirement(ticket) && self.acknowledge_text_retirement(ticket)
    }

    #[cfg_attr(not(target_os = "ios"), allow(dead_code))]
    pub(crate) fn refuse_text_retirement(&mut self, ticket: &Ticket, reason: &'static str) {
        if self.retirement.serial == ticket.serial {
            self.retirement.pending = None;
            self.retirement.prepared = None;
            self.retirement.reason = Some(reason);
        }
    }

    /// Host tests supply the native boundary explicitly. This is never native or
    /// OS proof, and is deliberately absent from application/Simulator builds.
    #[cfg(test)]
    pub(crate) fn controlled_text_retirement(&mut self) {
        let ticket = self
            .begin_text_retirement(40)
            .unwrap_or_else(|| panic!("discarded active owner"));
        assert!(self.complete_text_retirement(&ticket, 40, 41));
    }
}

#[cfg(test)]
#[path = "input_retirement_tests.rs"]
mod tests;
