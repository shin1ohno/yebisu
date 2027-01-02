//! How the terminal gets its input back: input_retirement.rs,
//! native_retirement.rs, find/retirement.rs, find/closing_press.rs and
//! palette/retirement.rs of 2c5fd08.
//!
//! herdr-uikit replaces the text view so that nothing UIKit still has for
//! the old one can arrive. The app holds a ticket meanwhile and opens its
//! fence only when the ticket still names the same owner. Two of the three
//! places that wait use two different calls of the SDK.
use super::{Focus, Legacy, World, native::Phase, surfaces::Owner};
use crate::{
    app::App,
    machine::{Out, Replaced},
};

pub(super) const PALETTE_REASON: &str = "Text input paused · retiring palette keyboard";

/// What waits on the main queue.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) enum Task {
    /// The foreground task `request_text_retirement` spawns.
    Retire,
    /// The SDK's `Opened` of the search panel or the rename field.
    FieldOpened,
    /// Its `InputRestored`, after it closed.
    InputRestored,
}

/// The ticket of either handoff (input_retirement.rs:4-22,
/// find/retirement.rs:7-27).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Ticket {
    owner: Owner,
    revision: u16,
    /// For the palette that opened over a retiring one.
    local: bool,
}

/// `Retirement` (input_retirement.rs:30-43).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Retirement {
    depth: u8,
    pending: Option<Ticket>,
    pub reason: Option<&'static str>,
    /// A reopened palette asks for its text view after two frames
    /// (palette/controller.rs:290-305).
    pub local_wanted: bool,
}

/// `Handoff` (find/retirement.rs:28-54).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct FindHandoff {
    pub paused: bool,
    pub needs_request: bool,
    pub reason: Option<&'static str>,
    /// The key whose press closed Find, the UI's until its release.
    pub closing_press: Option<String>,
    pending: Option<Ticket>,
    /// No draw since the field retired: it is still GPUI's handler.
    pub undrawn: bool,
}

impl Legacy {
    /// input_retirement.rs:97-109 `input_transition`.
    pub(super) fn transition<R>(
        &mut self,
        w: &mut World<'_>,
        change: impl FnOnce(&mut Self, &mut World<'_>) -> R,
    ) -> R {
        self.retirement.depth += 1;
        let result = change(self, w);
        self.retirement.depth -= 1;
        if self.retirement.depth == 0 {
            self.request_text_retirement(w);
        }
        result
    }

    /// native_retirement.rs:47-93. The request always starts from a task on
    /// the main queue, because the SDK refuses it inside a UIKit callback.
    pub(super) fn request_text_retirement(&mut self, w: &mut World<'_>) {
        if self.native_field_open() && !self.local_palette_retirement(w.app) {
            return;
        }
        if !self.input().requires_gesture() {
            return;
        }
        // One task is enough: a second one would find what the first left.
        if !self.tasks.contains(&Task::Retire) {
            self.tasks.push_back(Task::Retire);
            w.out.push(Out::AskQuiet);
        }
    }

    pub(super) fn run_task(&mut self, task: Task, w: &mut World<'_>) {
        match task {
            Task::Retire => {
                let local = self.local_palette_retirement(w.app);
                if self.retirement_owner_focused(local) {
                    self.submit_text_retirement(w);
                }
            }
            Task::FieldOpened => {
                if let Some(native) = &mut self.native
                    && native.phase == Phase::Presenting
                {
                    native.phase = Phase::Open;
                }
            }
            Task::InputRestored => self.input_restored(w),
        }
    }

    /// input_retirement.rs:77-94.
    fn retirement_owner_focused(&self, local: bool) -> bool {
        if local {
            self.focus == Focus::Palette
        } else {
            self.focus == Focus::Terminal
        }
    }

    /// native_retirement.rs:95-126 and input_retirement.rs:123-148
    /// (`begin_text_retirement`).
    fn submit_text_retirement(&mut self, w: &mut World<'_>) {
        let local = self.local_palette_retirement(w.app);
        if (self.native_field_open() && !local) || !self.input().requires_gesture() {
            return;
        }
        if local
            && !self
                .palette
                .session
                .as_ref()
                .is_some_and(|session| session.origin_current)
        {
            self.retirement.reason = Some("Text input paused · native owner changed");
            return;
        }
        if !local && !w.connected() && !self.view().needs_focus {
            return;
        }
        self.retirement.pending = Some(self.ticket(local, w.app));
        self.retirement.reason = Some("Text input paused · retiring previous composition");
        w.out.push(Out::Replace { held_keys: false });
    }

    fn ticket(&self, local: bool, app: &App) -> Ticket {
        Ticket {
            // The palette's owner, but with the destination the input has.
            owner: Owner {
                destination: self.input().destination,
                ..self.palette_owner(app)
            },
            revision: self.input().retirement_revision(),
            local,
        }
    }

    /// The SDK's answer to whichever request is out.
    pub(super) fn view_replaced(&mut self, went: Replaced, w: &mut World<'_>) {
        if let Replaced::Done { .. } = went
            && let Some(session) = &mut self.palette.session
        {
            session.origin_current = false;
        }
        if let Some(ticket) = self.find_handoff.pending.take() {
            self.complete_find_retirement(ticket, w.app);
        } else if let Some(ticket) = self.retirement.pending.take() {
            self.complete_text_retirement(ticket, went, w);
        }
    }

    /// native_retirement.rs:127-239: refused while a key is held; otherwise
    /// accepted if the owner is unchanged and the new view is first
    /// responder.
    fn complete_text_retirement(&mut self, ticket: Ticket, went: Replaced, w: &mut World<'_>) {
        let first_responder = match went {
            Replaced::KeyHeld => {
                self.retirement.reason = Some("Text input paused · release keys to resume text");
                return;
            }
            Replaced::Done { first_responder } => first_responder,
        };
        if !first_responder
            || self.ticket(ticket.local, w.app) != ticket
            || !self.retirement_owner_focused(ticket.local)
        {
            self.retirement.reason =
                Some("Text input paused · replacement not ready or owner changed");
            return;
        }
        // input_retirement.rs:161-193 `acknowledge_text_retirement`.
        if ticket.local {
            if let Some(session) = &mut self.palette.session {
                session.native_ready = true;
                self.drop_retiring();
            }
            return;
        }
        if self.input_mut().acknowledge_retirement(ticket.revision) {
            self.retirement.reason = None;
        }
    }

    // The palette's part.

    /// palette/retirement.rs:5-14: the palette that opened over a retiring
    /// one waits for a text view of its own.
    fn local_palette_retirement(&self, app: &App) -> bool {
        let (Some(session), Some(retiring)) = (&self.palette.session, &self.palette.retiring)
        else {
            return false;
        };
        retiring.retirement_prepared
            && retiring.owner.admits_reopen(&session.owner)
            && session.owner == self.palette_owner(app)
            && !session.native_ready
    }

    /// palette/retirement.rs:16-32.
    pub(super) fn inherits_retired_palette(&self, app: &App) -> bool {
        let Some(retiring) = &self.palette.retiring else {
            return false;
        };
        !self.palette.is_open()
            && retiring.retirement_prepared
            && retiring.undrawn
            && retiring.owner == self.palette_owner(app)
            && self.retirement.reason.is_none()
            && !self.input().requires_gesture()
            && self.focus == Focus::Terminal
            && self.active
            && !self.input_modal()
            && self.find.is_none()
            && !self.native_field_open()
    }

    // Find's handoff.

    /// find/retirement.rs:86-94.
    pub(super) fn inherits_retired_field(&self) -> bool {
        self.find.is_none() && !self.find_handoff.paused && self.find_handoff.undrawn
    }

    /// find/retirement.rs:114-120.
    pub(super) fn fence_find_handoff(&mut self) {
        self.find_handoff.paused = true;
        self.find_handoff.needs_request = true;
        self.find_handoff.pending = None;
        self.find_handoff.reason = Some("Text input paused · retiring search keyboard");
    }

    /// find/retirement.rs:121-145.
    fn find_input_owner(&self, app: &App) -> Option<Ticket> {
        if self.find.is_some()
            || self.view().navigating
            || self.palette.is_open()
            || self.input_modal()
        {
            return None;
        }
        let destination = self.destination(app)?;
        (self.input().destination == Some(destination)).then(|| self.ticket(false, app))
    }

    /// find/retirement.rs:212-273. This call of the SDK does not mind a held
    /// key, but is refused inside the KeyDown that closed Find.
    pub(super) fn request_find_retirement(&mut self, in_callback: bool, w: &mut World<'_>) {
        if !std::mem::take(&mut self.find_handoff.needs_request) {
            return;
        }
        let Some(ticket) = self.find_input_owner(w.app) else {
            self.find_handoff.needs_request = true;
            self.find_handoff.reason = Some("Text input paused · destination unavailable");
            return;
        };
        if in_callback {
            self.find_handoff.needs_request = true;
            self.find_handoff.reason = Some("Text input paused · keyboard callback still active");
            return;
        }
        self.find_handoff.pending = Some(ticket);
        w.out.push(Out::Replace { held_keys: true });
    }

    /// find/retirement.rs:170-211. The two ways out that ask no more leave
    /// the terminal paused until Find opens and closes again.
    fn complete_find_retirement(&mut self, ticket: Ticket, app: &App) {
        if self.focus != Focus::Terminal {
            self.find_handoff.reason = Some("Text input paused · keyboard owner changed");
            return;
        }
        if self.find_input_owner(app) != Some(ticket) {
            self.find_handoff.needs_request = true;
            self.find_handoff.reason = Some("Text input paused · keyboard owner changed");
            return;
        }
        if !self.input_mut().acknowledge_retirement(ticket.revision) {
            self.find_handoff.reason = Some("Text input paused · composition changed");
            return;
        }
        self.find_handoff.paused = false;
        self.find_handoff.reason = None;
    }

    // The press that closed Find.

    /// find/closing_press.rs:77-90. The press ledger tells a new press by
    /// the age of what is held; in the lab a key goes down again only after
    /// its release, so a KeyDown that is no repeat is a new press.
    pub(super) fn closing_press_owns(&mut self, key: &str, repeat: bool) -> bool {
        if self.find_handoff.closing_press.as_deref() != Some(key) {
            return false;
        }
        if repeat {
            return true;
        }
        self.find_handoff.closing_press = None;
        false
    }
    /// find/closing_press.rs:93-104.
    pub(super) fn end_closing_press(&mut self, key: &str) -> bool {
        if self.find_handoff.closing_press.as_deref() != Some(key) {
            return false;
        }
        self.drop_closing_press();
        true
    }
    /// find/closing_press.rs:106-110.
    pub(super) fn drop_closing_press(&mut self) {
        if let Some(key) = self.find_handoff.closing_press.take() {
            self.consumed.remove(&key);
        }
    }

    pub(super) fn settle_tickets(&mut self, mut owner: impl FnMut(&mut Owner), revision: u16) {
        for ticket in [&mut self.retirement.pending, &mut self.find_handoff.pending]
            .into_iter()
            .flatten()
        {
            owner(&mut ticket.owner);
            ticket.revision = u16::from(ticket.revision == revision);
        }
    }
}
