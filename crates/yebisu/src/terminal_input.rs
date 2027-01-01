//! Semantic input scoped to the currently displayed connection and target.
//! Modeled on sheprd-gpui input.rs at 398c132a0, not core_terminals/view.rs.
use crate::{
    input::Input,
    link::HeldInput,
    live::Live,
    terminal::{HeldKeys, InputTarget},
};
use gpui::{KeyDownEvent, Keystroke};
use sheprd_client::{ConnectOptions, protocol::ClientPaneInputEvent};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Destination {
    pub generation: u64,
    pub epoch: u64,
    pub boot: String,
    pub target: InputTarget,
}

pub(crate) fn destination(live: &Live, generation: u64) -> Option<Destination> {
    if !live.connected || live.version_mismatch.get().is_some() {
        return None;
    }
    let snapshot = live.snapshot.as_ref()?;
    let surface = live.surface.as_ref()?;
    if !crate::live::coherent(snapshot, surface) {
        return None;
    }
    let target = match &surface.popup {
        Some(popup) => InputTarget::Popup(popup.terminal_id.clone()),
        None => InputTarget::Pane(snapshot.focused_pane_id.clone()?),
    };
    Some(Destination {
        generation,
        epoch: live.input_epoch,
        boot: snapshot.boot_id.clone(),
        target,
    })
}

/// Why `destination` is `None`, for diagnostics only; `destination` decides.
pub(crate) fn gap(live: &Live) -> Option<&'static str> {
    if !live.connected || live.version_mismatch.get().is_some() {
        return Some("not-connected");
    }
    let (Some(snapshot), Some(surface)) = (live.snapshot.as_ref(), live.surface.as_ref()) else {
        return Some("no-destination");
    };
    if !crate::live::coherent(snapshot, surface) {
        return Some("incoherent");
    }
    match &surface.popup {
        Some(_) => None,
        None => snapshot
            .focused_pane_id
            .is_none()
            .then_some("no-destination"),
    }
}

/// A live connection names a focused pane but its matching surface has not
/// arrived, or disagrees on boot or revision (SH1-420): the destination is
/// expected back without user action. Read by the text gate only; the
/// destination itself is still `destination`'s answer.
pub(crate) fn frame_pending(live: &Live) -> bool {
    live.connected
        && live.version_mismatch.get().is_none()
        && live
            .snapshot
            .as_ref()
            .is_some_and(|snapshot| snapshot.focused_pane_id.is_some())
        && match (live.snapshot.as_ref(), live.surface.as_ref()) {
            (Some(snapshot), Some(surface)) => !crate::live::coherent(snapshot, surface),
            _ => true,
        }
}

/// Why a fresh control key press did not reach the terminal. Ctrl-C and
/// Ctrl-D used to vanish here with no record (D1, D2, D8 in the ctrl-keys
/// report); each reason now leaves a static code, never the key.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeyDrop {
    /// A native field closed under the user (#270); a tap ends it.
    HeldForTap,
    /// No destination: not connected, a frame pending, a detach.
    NoDestination,
    /// An IME composition owns the key (Enter, Escape, IME commands).
    Composing,
    /// The window is too small for one pane (L9).
    SizeHold,
}

impl KeyDrop {
    /// The diagnostics code (`diagnostics::CODES`).
    pub(crate) fn code(self) -> &'static str {
        match self {
            Self::HeldForTap => "key_dropped_held_for_tap",
            Self::NoDestination => "key_dropped_no_destination",
            Self::Composing => "key_dropped_composing",
            Self::SizeHold => "key_dropped_size_hold",
        }
    }
}

/// Ctrl-C and Ctrl-D mean "interrupt" and "end of input" to the remote
/// program, never an edit of marked text, so they end an open composition
/// instead of waiting behind it. Other keys keep the IME's meaning: Enter
/// and Escape confirm or cancel, and Ctrl-J, Ctrl-K or Ctrl-L convert.
fn ends_composition(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    modifiers.control
        && !modifiers.alt
        && !modifiers.shift
        && !modifiers.platform
        && !modifiers.function
        && matches!(keystroke.key.as_str(), "c" | "d")
}

/// Control-Command-Space (the emoji picker) and Control-Command-F (full
/// screen on a Mac) are the system's: Command as Ctrl must not turn them
/// into the program's Control-Space and Control-F.
fn is_system_chord(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    modifiers.control
        && modifiers.platform
        && modifiers.number_of_modifiers() == 2
        && matches!(keystroke.key.as_str(), "space" | "f")
}

/// Command-Period is Esc for a keyboard without that key, as elsewhere on an
/// iPad. With Command as Ctrl it stays the program's.
fn is_command_period(keystroke: &Keystroke) -> bool {
    let modifiers = keystroke.modifiers;
    keystroke.key == "." && modifiers.platform && modifiers.number_of_modifiers() == 1
}

/// A semantic event keeps the identity observed when it was generated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GeneratedInput {
    pub destination: Destination,
    pub event: ClientPaneInputEvent,
}

#[derive(Default)]
pub(crate) struct InputOptions {
    pub option_alt: bool,
    pub command_control: bool,
    pub caret_anchor: bool,
    /// Control-J is the input method's, never the program's (#1128).
    pub control_j_ime: bool,
}

#[derive(Default)]
pub(crate) struct TerminalInput {
    pub composition: Input,
    pub destination: Option<Destination>,
    pub held: HeldKeys,
    pub options: InputOptions,
    pending: Option<HeldInput>,
    cancelled: bool,
    /// The fence holds no discarded composition (the settings sheet), so a
    /// fresh key press may release it; a discard fence never sets this.
    key_resumes: bool,
    retirement_revision: u64,
    /// Input leaves at once: there is a destination, its surface has the
    /// requested size and nothing waits behind a full queue (`stalled`).
    pub ready: bool,
    /// The connection's command queue was full, so the oldest event waits in
    /// `pending` and later input stays behind it until `flush_terminal` gets
    /// through again.
    stalled: bool,
    pub report_all: bool,
    gap: Option<&'static str>,
    reported: std::cell::Cell<Option<&'static str>>,
    /// The window is too small for one pane (L9, Q1): nothing is queued or
    /// sent until it grows again.
    size_hold: bool,
    /// A native field closed under the user (#270: the rename field after a
    /// boot change): no key or text reaches the terminal until a terminal
    /// gesture (`fresh_gesture`). Unlike a discard fence, native retirement
    /// never ends it, and a detach, a sync or a reconnect keeps it.
    tap_hold: Option<&'static str>,
    /// The key of a press left to the input method (`leaves_to_ime`) is
    /// down: a Return UIKit types for it is not the user's.
    ime_press: bool,
    /// Herdr 1: another pane the daemon focuses while the user types holds
    /// the rest of the typing (`taken`). Set before each `sync`.
    pub guards_focus: bool,
    /// The last key or text for the terminal, and the last time this iPad
    /// chose where typing goes (a command, a switch, a tap).
    typed_at: Option<Instant>,
    chosen_at: Option<Instant>,
    /// Where that key or text went. It outlasts the moments without a
    /// destination: a new focus shows before its frame does.
    typed_into: Option<Destination>,
    /// The pane that took the focus while its typing waits (`FOCUS_TAKEN`).
    taken_by: Option<InputTarget>,
}

/// How long after a key the user still counts as typing (herdr-app #883).
const TYPING: Duration = Duration::from_secs(3);
/// Why typing waits after another client moved the focus.
const FOCUS_TAKEN: &str = "Another pane opened";

impl TerminalInput {
    pub fn sync(&mut self, live: &Live, generation: u64, size: Option<ConnectOptions>) {
        self.report_all = live.keyboard_report_all;
        let next = destination(live, generation);
        self.gap = gap(live);
        if next.is_some() {
            self.reported.set(None);
        }
        if self.destination != next {
            if !self.composition.text.is_empty() {
                // Choosing among candidates sends nothing for a while.
                self.note_typing();
            }
            if self.tap_hold == Some(FOCUS_TAKEN) {
                if self.focus_is_meant(next.as_ref()) {
                    self.tap_hold = None;
                } else if let Some(next) = &next {
                    self.taken_by = Some(next.target.clone());
                }
            }
            if self.guards_focus && self.tap_hold.is_none() && self.taken(live, next.as_ref()) {
                self.taken_by = next.as_ref().map(|next| next.target.clone());
                self.tap_hold = Some(FOCUS_TAKEN);
            }
            self.discard();
            self.held = HeldKeys::default();
            self.pending = None;
            self.stalled = false;
            self.destination = next;
        }
        // A tab at the computer's size takes keys at that size: the first one
        // gives it this iPad's (`core/keep.rs`).
        let sized = self.destination.is_some()
            && (live.watching
                || size.is_none_or(|size| {
                    live.surface.as_ref().is_some_and(|s| {
                        s.frame.width == size.surface_size.cols
                            && s.frame.height == size.surface_size.rows
                    })
                }));
        self.stalled &= sized && self.pending.is_some();
        self.ready = sized && !self.stalled;
    }
    fn note_typing(&mut self) {
        self.typed_at = Some(Instant::now());
        self.typed_into.clone_from(&self.destination);
    }
    /// Whether typing held for a pane that took the focus may go on without
    /// a tap: the pane typed into has the focus again, or this iPad chose
    /// another one since.
    fn focus_is_meant(&self, next: Option<&Destination>) -> bool {
        let Some(next) = next else { return false };
        let back = self.typed_into.as_ref().is_some_and(|old| {
            (old.generation, &old.boot, &old.target) == (next.generation, &next.boot, &next.target)
        });
        let chosen = self.chosen_at.is_some_and(|at| at.elapsed() < TYPING);
        back || (chosen && self.taken_by.as_ref() != Some(&next.target))
    }
    /// Whether `next` is a pane that another client focused while the user
    /// types into one that is still there. A closed pane's neighbour takes
    /// the typing as always, and so does a pane this iPad chose.
    fn taken(&self, live: &Live, next: Option<&Destination>) -> bool {
        let recent = |at: Option<Instant>| at.is_some_and(|at| at.elapsed() < TYPING);
        let (Some(old), Some(next)) = (&self.typed_into, next) else {
            return false;
        };
        let (InputTarget::Pane(old_pane), InputTarget::Pane(pane)) = (&old.target, &next.target)
        else {
            return false;
        };
        let snapshot = live.snapshot.as_ref();
        old_pane != pane
            && (old.generation, &old.boot) == (next.generation, &next.boot)
            && recent(self.typed_at)
            && !recent(self.chosen_at)
            && snapshot.is_some_and(|s| s.panes.iter().any(|known| known.pane_id == *old_pane))
    }
    pub fn accepts(&self, focused: bool, setup: bool) -> bool {
        focused && !setup && self.destination.is_some()
    }
    /// Drop the destination and queued keys without inventing a composition.
    /// An actual discarded composition remains fenced across repeated detaches.
    pub fn detach(&mut self) {
        self.discard();
        // P13 owners compare this revision: any detach invalidates their ticket.
        let revision = self.retirement_revision.saturating_add(1);
        let cancelled = self.cancelled;
        let key_resumes = self.key_resumes;
        let size_hold = self.size_hold;
        let tap_hold = self.tap_hold;
        let typed_at = self.typed_at;
        let typed_into = self.typed_into.take();
        let taken_by = self.taken_by.take();
        let options = std::mem::take(&mut self.options);
        *self = Self::default();
        self.options = options;
        self.cancelled = cancelled;
        self.key_resumes = key_resumes;
        self.retirement_revision = revision;
        self.size_hold = size_hold;
        self.tap_hold = tap_hold;
        self.typed_at = typed_at;
        self.typed_into = typed_into;
        self.taken_by = taken_by;
        self.chosen_at = Some(Instant::now());
    }
    /// L9: while `hold` is true the window is too small for one pane (Q1,
    /// D2), so no input reaches the terminal. Entering the hold drops what
    /// is queued, so nothing typed into a too-small window leaves later.
    /// Whether the window is too small for one pane, so nothing is sent.
    pub fn holds_size(&self) -> bool {
        self.size_hold
    }
    pub fn hold_for_size(&mut self, hold: bool) {
        if hold && !self.size_hold {
            self.pending = None;
            self.held = HeldKeys::default();
        }
        self.size_hold = hold;
    }
    /// #270: hold keys and text away from the terminal until it is tapped,
    /// for `reason` (the closed field's status text). What is queued or held
    /// is dropped, so nothing typed before the hold leaves later either.
    pub fn hold_until_tap(&mut self, reason: &'static str) {
        self.discard();
        self.pending = None;
        self.held = HeldKeys::default();
        self.tap_hold = Some(reason);
    }
    /// Why keys and text wait for a terminal tap, if they do.
    pub fn held_until_tap(&self) -> Option<&'static str> {
        self.tap_hold
    }
    /// The native text client is shared across hosts, unlike terminal queues.
    pub fn retain_discard(&mut self, cancelled: bool) {
        if cancelled && !self.cancelled {
            self.record_discard();
        }
    }
    /// A boundary that took text input away (the settings sheet) fences late
    /// native commits until the next fresh key press. It holds no discarded
    /// composition, so unlike a discard a new press releases it before UIKit
    /// types the key (SH1-156 review F1); a held key from the sheet does not.
    pub fn fence(&mut self) {
        if !self.cancelled {
            self.record_discard();
            self.key_resumes = true;
        }
    }
    /// A rejected marked callback can still have a later native commit.
    pub fn reject_mark(&mut self, text: &str) {
        self.discard();
        if !text.is_empty() {
            self.record_discard();
        }
    }
    pub fn discard(&mut self) {
        if !self.composition.text.is_empty() {
            self.record_discard();
        }
        self.composition = Input::default();
    }
    pub fn retirement_revision(&self) -> u64 {
        self.retirement_revision
    }
    /// Records once per reason why typed text cannot reach a terminal. Without it a
    /// positive control that never arrives looks the same as no input at all.
    pub fn report_drop(&self, observation: &crate::observation::Observation) {
        let reason = if self.tap_hold.is_some() {
            Some("held-for-tap")
        } else if self.destination.is_none() {
            Some(self.gap.unwrap_or("no-destination"))
        } else if self.cancelled {
            Some("fenced")
        } else {
            None
        };
        self.report(reason, observation);
    }
    /// Why a fresh control key press that `key_down` answered (`sent`)
    /// does not reach the terminal, if it does not. A repeat or a key
    /// without Control is never reported: a printable key `key_down`
    /// declines is UIKit's to type, not a drop.
    pub fn key_drop(&self, event: &KeyDownEvent, sent: bool) -> Option<KeyDrop> {
        if event.is_held || !event.keystroke.modifiers.control {
            return None;
        }
        if sent {
            // `queue` refuses it (L9).
            return self.size_hold.then_some(KeyDrop::SizeHold);
        }
        if self.tap_hold.is_some() {
            Some(KeyDrop::HeldForTap)
        } else if self.destination.is_none() {
            Some(KeyDrop::NoDestination)
        } else if !self.composition.text.is_empty() {
            Some(KeyDrop::Composing)
        } else {
            None
        }
    }
    /// Records a dropped control key: its static code in the diagnostics log
    /// on every press, and its reason once per reason, as `report_drop`.
    pub fn report_key_drop(&self, dropped: KeyDrop, observation: &crate::observation::Observation) {
        crate::diagnostics::record(dropped.code());
        let reason = match dropped {
            KeyDrop::HeldForTap => "held-for-tap",
            KeyDrop::NoDestination => self.gap.unwrap_or("no-destination"),
            KeyDrop::Composing => "composing",
            KeyDrop::SizeHold => "size-hold",
        };
        self.report(Some(reason), observation);
    }
    fn report(&self, reason: Option<&'static str>, observation: &crate::observation::Observation) {
        if self.reported.get() == reason {
            return;
        }
        self.reported.set(reason);
        if let Some(reason) = reason {
            observation.record(serde_json::json!({"kind":"input-dropped", "reason":reason}));
        }
    }
    /// How much longer the user counts as typing into the terminal, if they
    /// do: a sheet nobody asked for just now waits that long.
    pub fn typing_for(&self) -> Option<Duration> {
        if !self.composition.text.is_empty() {
            return Some(TYPING);
        }
        let left = TYPING.checked_sub(self.typed_at?.elapsed())?;
        (!left.is_zero()).then_some(left)
    }
    pub fn requires_gesture(&self) -> bool {
        self.cancelled
    }
    fn record_discard(&mut self) {
        self.cancelled = true;
        self.key_resumes = false;
        self.retirement_revision = self.retirement_revision.saturating_add(1);
    }
    /// Called only after a correlated native client retirement callback.
    /// The revision must match: a detach, discard or rejected mark since the
    /// request invalidates it. Without a discard fence (a P13 search close with
    /// no terminal composition) a matching revision has nothing to release and
    /// still settles the owner. Saturation is permanently closed: an old
    /// receipt must never match again.
    pub fn acknowledge_retirement(&mut self, revision: u64) -> bool {
        if revision != self.retirement_revision || revision == u64::MAX {
            return false;
        }
        if self.cancelled {
            self.composition = Input::default();
            self.cancelled = false;
            self.key_resumes = false;
        }
        true
    }
    /// The native search panel closed and UIKit gave the text view first
    /// responder back. Same rule as a retirement receipt: only a revision
    /// unchanged since the search opened releases a discard fence.
    pub fn release_after_native_search(&mut self, revision: u64) -> bool {
        self.acknowledge_retirement(revision)
    }
    /// An explicit terminal gesture (Paste, Select off, a tap on the terminal)
    /// starts new input under the settled P8 contract (docs/p8-contract.md).
    /// A hardware key press never calls this: only native retirement releases
    /// a discard fence without a gesture (SH1-156).
    pub fn fresh_gesture(&mut self) {
        self.cancelled = false;
        self.key_resumes = false;
        self.tap_hold = None;
        self.chosen_at = Some(Instant::now());
    }
    /// A key was pressed, on a keyboard or on the key bar: a person types
    /// here again, so a fence without a composition (`fence`) ends.
    pub fn fresh_press(&mut self) {
        if self.key_resumes {
            self.cancelled = false;
            self.key_resumes = false;
        }
    }
    pub fn mark(&mut self, text: &str, selected: Option<std::ops::Range<usize>>) {
        if self.destination.is_none() || self.cancelled || self.tap_hold.is_some() {
            self.reject_mark(text);
            return;
        }
        self.note_typing();
        self.composition = Input::default();
        self.composition.replace(None, text, true, selected);
    }
    pub fn replace(
        &mut self,
        range: Option<std::ops::Range<usize>>,
        text: &str,
    ) -> Option<GeneratedInput> {
        if let (Some(range), Some(marked)) = (&range, &self.composition.marked)
            && range.start <= range.end
            && marked.start <= range.start
            && range.end <= marked.end
            && range != marked
        {
            // UIKit selection deletion/replacement edits uncommitted text.
            self.composition
                .replace(Some(range.clone()), text, false, None);
            let end = self.composition.text.encode_utf16().count();
            self.composition.marked = (end > 0).then_some(0..end);
            return None;
        }
        self.commit(text)
    }
    /// Whether the press is the input method's by the user's choice, with or
    /// without a composition: it must go on to UIKit untouched.
    pub fn leaves_to_ime(&mut self, event: &KeyDownEvent) -> bool {
        let modifiers = event.keystroke.modifiers;
        let left = self.options.control_j_ime
            && event.keystroke.key == "j"
            && modifiers.control
            && modifiers.number_of_modifiers() == 1;
        self.ime_press = left;
        left
    }
    /// Whether the press is only the line break UIKit types, once or again
    /// and again, while such a key is down and no input method takes it.
    /// herdr-uikit makes a Return key of it (its editing.rs `insert_text`).
    pub fn is_ime_newline(&self, event: &KeyDownEvent) -> bool {
        self.ime_press && event.keystroke.key == "enter" && !event.keystroke.modifiers.modified()
    }
    /// `key` went up: the next Return is the user's.
    pub fn ime_press_ended(&mut self, key: &str) {
        self.ime_press &= key != "j";
    }
    pub fn commit(&mut self, text: &str) -> Option<GeneratedInput> {
        self.composition = Input::default();
        if self.cancelled
            || self.tap_hold.is_some()
            || self.destination.is_none()
            || text.is_empty()
        {
            return None;
        }
        self.generated(ClientPaneInputEvent::TextCommit(text.into()))
    }
    pub fn key_down(&mut self, event: &KeyDownEvent, report_all: bool) -> Option<GeneratedInput> {
        self.key_down_as(event, report_all, false)
    }
    /// `key_down` for a key that names Alt itself, as a key of the key bar
    /// does: Alt is Alt then, whatever the hardware Option key types, and
    /// Control-J is Control-J, as no input method would get it.
    pub fn chord_down(&mut self, event: &KeyDownEvent, report_all: bool) -> Option<GeneratedInput> {
        self.key_down_as(event, report_all, true)
    }
    fn key_down_as(
        &mut self,
        event: &KeyDownEvent,
        report_all: bool,
        named: bool,
    ) -> Option<GeneratedInput> {
        self.held.forget(&event.keystroke.key);
        // A key press cannot acknowledge native composition cancellation; it
        // only ends a fence that holds none (`fence`).
        if !event.is_held {
            self.fresh_press();
        }
        self.destination.as_ref()?;
        if self.tap_hold.is_some() || (!named && self.leaves_to_ime(event)) {
            return None;
        }
        if !self.composition.text.is_empty() {
            if !ends_composition(&event.keystroke) {
                return None;
            }
            // The same discard as a remote pane change: the fence holds any
            // late native commit until the native client is retired.
            self.discard();
        }
        let mut mapped = event.clone();
        if !self.options.command_control && is_command_period(&mapped.keystroke) {
            mapped.keystroke = Keystroke {
                key: "escape".into(),
                ..Keystroke::default()
            };
        }
        if self.options.command_control
            && mapped.keystroke.modifiers.platform
            && !is_system_chord(&mapped.keystroke)
        {
            mapped.keystroke.modifiers.platform = false;
            mapped.keystroke.modifiers.control = true;
        }
        let alt_keys = named || self.options.option_alt;
        // Held under its own name, which is what its release tells.
        let pressed = &event.keystroke.key;
        let event = crate::terminal::key_input(&mapped, alt_keys)?;
        let event = self.held.press(pressed, event, report_all);
        self.generated(event)
    }
    fn generated(&self, event: ClientPaneInputEvent) -> Option<GeneratedInput> {
        Some(GeneratedInput {
            destination: self.destination.clone()?,
            event,
        })
    }
    pub fn key_up(&mut self, key: &str) -> Option<GeneratedInput> {
        let event = self.held.release(key)?;
        if !self.report_all {
            return None;
        }
        self.generated(event)
    }
    pub fn queue(&mut self, input: GeneratedInput) -> bool {
        if self.size_hold {
            return false;
        }
        let Some(target) = &self.destination else {
            return false;
        };
        if target != &input.destination {
            return false;
        }
        if !matches!(input.event, ClientPaneInputEvent::Mouse { .. }) {
            self.typed_at = Some(Instant::now());
            self.typed_into = Some(input.destination.clone());
        }
        self.pending
            .get_or_insert_with(|| HeldInput::new(target.boot.clone(), target.target.clone()))
            .push(input.event)
    }
    /// Queues a run of keys that only mean something together: all, or none
    /// when other input still waits.
    pub fn queue_run(&mut self, run: Vec<GeneratedInput>) -> bool {
        let Some(target) = self.destination.as_ref().filter(|_| !self.size_hold) else {
            return false;
        };
        run.iter().all(|input| &input.destination == target)
            && self
                .pending
                .get_or_insert_with(|| HeldInput::new(target.boot.clone(), target.target.clone()))
                .push_run(run.into_iter().map(|input| input.event))
    }
    pub fn next(&mut self) -> Option<ClientPaneInputEvent> {
        if !(self.ready || self.stalled) || self.size_hold {
            return None;
        }
        let target = self.destination.as_ref()?;
        let next = self.pending.as_mut()?.pop(&target.boot, &target.target);
        if next.is_none() && self.stalled {
            self.stalled = false;
            self.ready = true;
        }
        next
    }
    /// The queue had no room for `event`, which `next` just gave: it stays
    /// the oldest, and nothing overtakes it.
    pub fn stall(&mut self, event: ClientPaneInputEvent) {
        if let Some(pending) = &mut self.pending {
            pending.put_back(event);
            self.stalled = true;
            self.ready = false;
        }
    }
    /// Whether input waits for room in the connection's queue.
    #[cfg(test)]
    pub fn stalled(&self) -> bool {
        self.stalled
    }
    /// Whether typed input waits that may leave now: a paint found the size
    /// right again, and no frame has to come after it.
    pub fn may_leave(&self) -> bool {
        (self.ready || self.stalled)
            && !self.size_hold
            && self.pending.as_ref().is_some_and(|held| !held.is_empty())
    }
    /// Whether typed input still waits for a frame of the requested size, or
    /// nothing may be sent at all (L9): a paste sent past the queue now would
    /// overtake it.
    pub fn holds_back(&self) -> bool {
        self.size_hold || !self.ready && self.pending.as_ref().is_some_and(|held| !held.is_empty())
    }
    /// Read-only gate for the P13 probe's after-close barriers: nothing is
    /// held and the last sync found the surface at the requested size, so
    /// input generated so far has already left through `next`.
    #[cfg(any(
        test,
        all(target_os = "ios", target_abi = "sim", feature = "p13-native-probe")
    ))]
    pub fn flushed(&self) -> bool {
        self.ready && self.pending.as_ref().is_none_or(HeldInput::is_empty)
    }
}

#[cfg(test)]
#[path = "terminal_input_tests.rs"]
mod tests;
