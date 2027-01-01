//! Turns what the app does into events of the session's record
//! (docs/device-session.md). `check_tap!(@name(..))` in the app calls the
//! functions re-exported here; without a running tape each returns at once.
//!
//! # How input reaches yebisu
//!
//! Read in herdr-uikit 70a6c3a (`window/text_input/{keys,editing,actions}.rs`,
//! `window/state/press_ledger.rs`, `menu/mod.rs`); the first session on an iPad
//! still has to confirm it.
//!
//! | Source | What yebisu gets | How to tell |
//! |---|---|---|
//! | Hardware key | `pressesBegan:` notes the press in the window's ledger, then `KeyDown`; a held key repeats from the SDK's timer with `is_held`; the release is a `KeyUp` | the ledger (`native_hardware_hold().keyed`) holds one press more than before |
//! | Hardware key while a text is composed, or a printable one under a Japanese input source | UIKit gets the press first, so there is no `KeyDown`: only marked text or a commit, then the `KeyUp` | a `KeyUp` without a `KeyDown`; no other source sends one |
//! | Software keyboard, letters | `insertText:` becomes `replace_text_in_range`: a commit, no key | no key event at all |
//! | Software keyboard, Return and Delete | `KeyDown` and `KeyUp` in one call, with no press behind them | the ledger did not grow |
//! | Dictation | `insertDictationResult:` becomes the same `replace_text_in_range` as `insertText:` | not told apart from the software keyboard |
//! | A terminal key on yebisu's bar | `press_bar_key` or a tap on the band, no UIKit key | the tap in `press_key_band` |
//! | Copy, Cut, Paste, Select All of UIKit | a `KeyDown` made from Command and a letter inside `native_edit_action()` | that function; when the Command key is freshly in the ledger, a hardware chord made UIKit run it |
//! | Another command of the menu bar | the GPUI action `NativeCommand`, no key; UIKit's key command for a chord comes as a `KeyDown` whose press no view saw | the action; or the key state without a ledger entry (`key_state_only`) |
//!
//! `observed_ever` of the ledger is no proof: the SDK sets it for every
//! `KeyDown`, made ones included. A lost release leaves its press in the
//! ledger, so the count is compared with the one before the key, never with 0.
//! On a Mac a chord can wait its turn and arrive after its release; it is then
//! recorded as software, which proves nothing, rather than as hardware.
//!
//! # What was painted
//!
//! A cause is recorded in its callback, the picture when its frame is whole:
//! [`frame_begins`] starts a frame, the parts report while it is painted
//! ([`part`] and the taps of the painters), and after the draw they are compared
//! with the frame before (`watch::frame_done`). What UIKit draws itself is read
//! from its views ([`native`]), and a poll in between records what moved
//! without a frame ([`pulse`]).
//!
//! # Whose text
//!
//! [`privacy::may_record`] decides for every event that carries text (rule 5).
use super::tap;
use state::SAVED_HOST;
use std::cell::RefCell;
use yebisu_check::event::{Event, Field, Rect};

#[path = "recorder_canvas.rs"]
mod canvas;
#[path = "recorder_core.rs"]
pub(crate) mod core;
#[path = "recorder_fields.rs"]
mod fields;
#[path = "recorder_find.rs"]
mod find;
#[path = "recorder_header.rs"]
mod header;
#[path = "recorder_hosts.rs"]
mod hosts;
#[path = "recorder_keys.rs"]
mod keys;
#[path = "recorder_native.rs"]
mod native;
#[path = "recorder_observer.rs"]
mod observer;
#[path = "recorder_parts.rs"]
mod parts;
#[path = "recorder_place.rs"]
mod place;
#[path = "recorder_privacy.rs"]
mod privacy;
#[path = "recorder_state.rs"]
mod state;
#[path = "recorder_system.rs"]
mod system;
#[path = "recorder_text.rs"]
mod text;
#[path = "recorder_trace.rs"]
pub(crate) mod trace;
#[path = "recorder_watch.rs"]
mod watch;

pub(crate) use canvas::{looks_for, painted_row, surface};
pub(crate) use fields::{closing, form, rename_closed, search_closed};
pub(crate) use find::{cells_of, gave_up, place_of_address, row_beside_keyboard};
pub(crate) use header::header;
pub(crate) use hosts::dialed;
#[cfg(test)]
pub(crate) use keys::pretend;
pub(crate) use keys::{
    band_key, by_the_app, command, commit_became_key, declined, edit_key, key_command, latched,
    menu_command, menu_refused, native_edit, prefix_key, queued, refused, released, sending,
    typed_key,
};
pub(crate) use parts::{caret, ends, listed_hosts, paints, part, tinted, underlined, words};
pub(crate) use place::{Drawn, asked, asked_line, painted};
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) use state::snapshot;
pub(crate) use state::{
    accepts, diagnostic, edit_menu, edit_menu_over, edits, gate, geometry, key_kept, lifecycle,
    menu_row, picked, pulse, whose,
};
pub(crate) use system::{notified, opened, pasted, pasted_text, put_on_the_pasteboard};
pub(crate) use text::{
    because, client_asked, client_kept, client_replaced, copying, destination_change, discarded,
    dropped, marked, marking, typed, typing,
};
#[cfg(all(test, not(target_os = "ios")))]
pub(crate) use watch::frame_done;
pub(crate) use watch::{card, frame_begins, ground, watch};

/// What the recorder remembers between two taps. GPUI and its input callbacks
/// run on one thread, so the state is that thread's; a new tape starts it anew.
struct State {
    tape: u64,
    /// The address the terminal on the screen is connected to; empty without one.
    target: String,
    /// Names of the saved hosts, which no event may carry; unknown until the
    /// first `state::snapshot`.
    saved: Option<Vec<String>>,
    /// Texts the session itself put on the screen or the pasteboard.
    shown: Vec<String>,
    /// Who takes text, as of the last frame.
    field: Field,
    /// What that field holds, when it is one of yebisu's own.
    held: String,
    /// Window points per GPUI point (the app zoom).
    scale: f32,
    /// A key whose fate is not known yet.
    key: Option<keys::Pressed>,
    /// What happened because of that key, to be recorded after it.
    waiting: Vec<Event>,
    keys: keys::Held,
    edit: Option<text::Edit>,
    /// The text callback UIKit is in, as the SDK traced it.
    callback: Option<trace::Callback>,
    /// Why the next discard happens.
    why: Option<&'static str>,
    /// yebisu put something on the pasteboard: the text, if it may be recorded.
    copying: Option<Option<String>>,
    ask: Option<place::Ask>,
    /// The same for the caret, which GPUI asks for on every frame.
    caret: Option<place::Ask>,
    parts: parts::Picture,
    canvas: canvas::Canvas,
    native: native::Native,
    observer: observer::Observer,
    fields: fields::Fields,
    hosts: hosts::Hosts,
    /// The pasteboard's count right after the session wrote to it.
    put: Option<i64>,
    /// The window, in its own points.
    window: Option<Rect>,
    /// The window has a size the terminal was not painted in yet.
    resized: bool,
    last_place: Option<&'static str>,
    contact: watch::Contact,
    ground: Option<watch::Ground>,
    /// Where the session's own card is on the screen.
    card: Option<gpui::Bounds<gpui::Pixels>>,
    last: state::Last,
}

impl State {
    fn new(tape: u64) -> Self {
        Self {
            tape,
            target: String::new(),
            saved: None,
            shown: Vec::new(),
            field: Field::Nowhere,
            held: String::new(),
            scale: 1.0,
            key: None,
            waiting: Vec::new(),
            keys: keys::Held::default(),
            edit: None,
            callback: None,
            why: None,
            copying: None,
            ask: None,
            caret: None,
            parts: parts::Picture::default(),
            canvas: canvas::Canvas::default(),
            native: native::Native::default(),
            observer: observer::Observer::default(),
            fields: fields::Fields::default(),
            hosts: hosts::Hosts::default(),
            put: None,
            window: None,
            resized: false,
            last_place: None,
            contact: watch::Contact::default(),
            ground: None,
            card: None,
            last: state::Last::default(),
        }
    }

    /// Records `event`, or keeps it until the running key is recorded: a
    /// discard Control-C caused belongs after the Control-C.
    fn emit(&mut self, event: Event) {
        if self.key.is_none() {
            tap::record(|| event);
        } else if self.waiting.len() < WAITING {
            self.waiting.push(event);
        } else {
            tap::record(|| Event::Lost { count: 1 });
        }
    }
}

/// Texts of the session kept for [`shows`]; a session has about a hundred.
const SHOWN: usize = 512;
/// Events one key may cause before its fate is known; two are usual.
const WAITING: usize = 64;

thread_local! {
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// Runs `f` on the state of the running tape; nothing without one.
fn with<R>(f: impl FnOnce(&mut State) -> R) -> Option<R> {
    let tape = tap::running()?;
    STATE.with(|slot| {
        let Ok(mut slot) = slot.try_borrow_mut() else {
            // A tap inside a tap: a hole in the record, so say so.
            tap::record(|| Event::Lost { count: 1 });
            return None;
        };
        if slot.as_ref().is_none_or(|state| state.tape != tape) {
            *slot = Some(State::new(tape));
        }
        slot.as_mut().map(f)
    })
}

/// Tells the recorder a text the session puts on the screen or the pasteboard
/// itself, so a copy or a typed address equal to it may be recorded.
pub(crate) fn shows(text: &str) {
    with(|state| {
        if !state.shown.iter().any(|shown| shown == text) {
            if state.shown.len() == SHOWN {
                state.shown.remove(0);
            }
            state.shown.push(text.to_owned());
        }
    });
}

/// Forgets which facts of the screen are recorded, so the next frame records
/// them all: a session begins, or some were lost.
pub(crate) fn afresh() {
    #[cfg(any(test, target_os = "ios"))]
    system::network::afresh();
    with(|state| {
        state.last = state::Last::default();
        state.last_place = None;
        state.parts.afresh();
        state.hosts.afresh();
        state.canvas_afresh();
    });
}

/// Whether the tap at `file` and `line` does anything. A host test silences one
/// at a time and must see that it is missed (recorder_tours_tests.rs).
#[cfg(not(test))]
pub(crate) const fn works(_file: &str, _line: u32) -> bool {
    true
}
#[cfg(test)]
pub(crate) use tours::works;

#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_buttons_tests.rs"]
mod buttons_tests;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_drawn_tests.rs"]
mod drawn_tests;
#[cfg(test)]
#[path = "recorder_facts_tests.rs"]
mod facts_tests;
#[cfg(test)]
#[path = "recorder_honesty_tests.rs"]
mod honesty_tests;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_hosts_tests.rs"]
mod hosts_tests;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_review_tests.rs"]
mod review_tests;
#[cfg(test)]
#[path = "recorder_rig_tests.rs"]
pub(crate) mod rig;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_says_tests.rs"]
pub(crate) mod says;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_system_tests.rs"]
mod system_tests;
#[cfg(test)]
#[path = "recorder_tests.rs"]
mod tests;
#[cfg(test)]
#[path = "recorder_tours_tests.rs"]
pub(crate) mod tours;
#[cfg(all(test, not(target_os = "ios")))]
#[path = "recorder_views_tests.rs"]
mod views_tests;
