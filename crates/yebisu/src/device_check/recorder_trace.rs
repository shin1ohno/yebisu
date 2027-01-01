//! Which text client UIKit called, and by which call.
//!
//! herdr-uikit gives a device build no callback's client. With
//! `HERDR_IOS_COMPOSITION_DIAGNOSTICS` set it traces each one instead, on the
//! main thread and just before it asks the app: the client's number, whether that
//! client had been replaced, the operation and whether it was first responder
//! (`text_input/editing.rs`). No text and no range is in the trace, and only the
//! fields named here are read. It goes to the running tape and never to the
//! diagnostics log (`diagnostics.rs`), which takes static codes of two other
//! targets only.
//!
//! A replaced client never reaches the app: the SDK fences it. Its call is
//! recorded from the trace alone, as refused and with its text withheld, because
//! the trace does not tell it.
use super::{State, state::WITHHELD, with};
use tracing::{Level, Metadata, field::Visit};
use yebisu_check::event::{Event, Via};

const CALLBACKS: &str = "herdr_uikit::window::text_input::editing";
/// Warns when iPadOS did not open an address.
const SYSTEM: &str = "herdr_uikit::platform::system";
#[cfg(all(target_os = "ios", feature = "device-check"))]
const SWITCH: &str = "HERDR_IOS_COMPOSITION_DIAGNOSTICS";

/// Has the SDK trace its text callbacks. Call it first of all in `main`: no
/// other thread may run while the environment changes.
#[cfg(all(target_os = "ios", feature = "device-check"))]
#[allow(unsafe_code, reason = "sets one variable before any thread starts")]
pub(crate) fn switch_on() {
    // SAFETY: `app::run` calls this before it starts a thread or UIKit does.
    unsafe { std::env::set_var(SWITCH, "1") };
}

/// Whether the recorder wants this trace.
pub(crate) fn hears(metadata: &Metadata<'_>) -> bool {
    metadata.target() == CALLBACKS
        || (metadata.target() == SYSTEM && *metadata.level() == Level::WARN)
}

/// A callback of UIKit as the SDK traced it.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Callback {
    client: Option<u64>,
    retired: bool,
    operation: Option<Operation>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Operation {
    Insert,
    Mark,
    Unmark,
    Replace,
    /// It brings no text.
    Other,
}

impl Visit for Callback {
    fn record_u64(&mut self, field: &tracing::field::Field, value: u64) {
        if field.name() == "client" {
            self.client = Some(value);
        }
    }
    fn record_bool(&mut self, field: &tracing::field::Field, value: bool) {
        if field.name() == "retired" {
            self.retired = value;
        }
    }
    fn record_str(&mut self, field: &tracing::field::Field, value: &str) {
        if field.name() == "operation" {
            self.operation = Some(match value {
                "insert_text" | "insert_dictation" => Operation::Insert,
                "set_marked_text" => Operation::Mark,
                "unmark_text" => Operation::Unmark,
                "replace_range" => Operation::Replace,
                _ => Operation::Other,
            });
        }
    }
    fn record_debug(&mut self, _: &tracing::field::Field, _: &dyn std::fmt::Debug) {}
}

/// Takes in a trace that [`hears`] wants.
pub(crate) fn heard(event: &tracing::Event<'_>) {
    if event.metadata().target() == SYSTEM {
        with(|state| {
            state.emit(Event::Screen {
                key: "open_refused".into(),
                value: true.into(),
            });
        });
        return;
    }
    let mut callback = Callback::default();
    event.record(&mut callback);
    if callback.operation.is_some() {
        with(|state| {
            state.settle_callback();
            state.callback = Some(callback);
        });
    }
}

/// The client, whether it had been replaced, and the call.
pub(super) type Caller = (Option<u64>, bool, Option<Via>);

impl State {
    /// Who made the callback that reaches the app now. Without a trace nobody
    /// is known.
    pub(super) fn caller(&mut self) -> Caller {
        let callback = self.callback.take().unwrap_or_default();
        let via = match callback.operation {
            Some(Operation::Insert) => Some(Via::Insert),
            Some(Operation::Unmark) => Some(Via::Unmark),
            _ => None,
        };
        (callback.client, callback.retired, via)
    }

    /// The callback is over, or another begins. One of a replaced client that
    /// the app never saw is recorded as such.
    pub(super) fn settle_callback(&mut self) {
        let Some(callback) = self.callback.take().filter(|callback| callback.retired) else {
            return;
        };
        let (field, text) = (self.field, WITHHELD.to_owned());
        let (client, retired, accepted) = (callback.client, true, false);
        let via = match callback.operation {
            Some(Operation::Mark) => {
                return self.emit(Event::Mark {
                    field,
                    text,
                    selected: None,
                    accepted,
                    at: None,
                    client,
                    retired,
                });
            }
            Some(Operation::Insert) => Some(Via::Insert),
            Some(Operation::Unmark) => Some(Via::Unmark),
            Some(Operation::Replace) => None,
            Some(Operation::Other) | None => return,
        };
        self.emit(Event::Commit {
            field,
            text,
            composing: false,
            accepted,
            via,
            client,
            retired,
        });
    }
}
