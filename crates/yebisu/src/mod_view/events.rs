//! What the drawn region tells the runner. Taps, keys and hovers stay in
//! order; a size, a scroll offset, a text's layout and the region's
//! visibility are states, of which only the latest counts.
use super::{Error, Result, Scene};
use std::{collections::VecDeque, sync::Arc};
use yebisu_mod_wire as wire;

/// Events held for the line. The UI thread never waits on the line: when the
/// queue is full a new event is dropped and counted, never blocked on.
pub(crate) const EVENT_CAPACITY: usize = 64;

/// Lengths are in GPUI pixels, the unit a node's `w` and `h` are drawn in at
/// every app zoom.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EventKind {
    Click,
    Key,
    /// The pointer came over the node, or left it.
    Hover(bool),
    /// One of the mod's own default keys; the event's `key` is its name.
    Command,
    Size {
        width: f32,
        height: f32,
    },
    /// Whether the person can see the region.
    Visible(bool),
    /// How far a list is scrolled from its top left.
    Scroll {
        x: f32,
        y: f32,
    },
    Layout(TextLayout),
}

/// How a text was laid out on this screen.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct TextLayout {
    pub(crate) width: f32,
    /// The height of all lines, drawn or not.
    pub(crate) height: f32,
    pub(crate) lines: usize,
    /// Some lines do not fit what is drawn.
    pub(crate) overflow: bool,
}

/// The kinds of event of which only the latest counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum State {
    Size,
    Visible,
    Scroll,
    Layout,
}

/// A change below this is a rounding, not another size.
const SAME: f32 = 0.5;

impl EventKind {
    pub(super) fn state(self) -> Option<State> {
        Some(match self {
            Self::Click | Self::Key | Self::Hover(_) | Self::Command => return None,
            Self::Size { .. } => State::Size,
            Self::Visible(_) => State::Visible,
            Self::Scroll { .. } => State::Scroll,
            Self::Layout(_) => State::Layout,
        })
    }

    /// Whether `self` says nothing new after `other`.
    pub(super) fn repeats(self, other: Self) -> bool {
        let same = |a: f32, b: f32| (a - b).abs() < SAME;
        match (self, other) {
            (
                Self::Size { width, height },
                Self::Size {
                    width: w,
                    height: h,
                },
            ) => same(width, w) && same(height, h),
            (Self::Scroll { x, y }, Self::Scroll { x: left, y: top }) => {
                same(x, left) && same(y, top)
            }
            (Self::Layout(a), Self::Layout(b)) => {
                a.lines == b.lines
                    && a.overflow == b.overflow
                    && same(a.width, b.width)
                    && same(a.height, b.height)
            }
            _ => self == other,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Click => "click",
            Self::Key => "key",
            Self::Hover(_) => "hover",
            Self::Command => "command",
            Self::Size { .. } => "size",
            Self::Visible(_) => "visibility",
            Self::Scroll { .. } => "scroll",
            Self::Layout(_) => "text layout",
        }
    }
}

/// The terminal the person was on when the event happened, by Herdr's IDs.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Origin {
    pub(crate) space: Option<String>,
    pub(crate) tab: Option<String>,
    pub(crate) pane: Option<String>,
}

/// One routed event. `target` is the wire node index in view `generation` of
/// publication `pub_rev`; `callback` is the callback ID the node carried.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ModEvent {
    pub(crate) generation: u64,
    pub(crate) pub_rev: u64,
    pub(crate) target: usize,
    /// 0 for what the runner is told without a callback.
    pub(crate) callback: u64,
    pub(crate) kind: EventKind,
    /// The keystroke with its modifiers, as `Hit::Key` spells it.
    pub(crate) key: Option<String>,
    pub(crate) origin: Option<Arc<Origin>>,
}

impl ModEvent {
    pub(crate) fn new(
        scene: &Scene,
        target: usize,
        callback: u64,
        kind: EventKind,
        key: Option<String>,
    ) -> Self {
        Self {
            generation: scene.generation,
            pub_rev: scene.pub_rev,
            target,
            callback,
            kind,
            key,
            origin: None,
        }
    }

    /// The wire `Action` the line would carry, with its body digest. The
    /// operation sequence, event ID and display lease come from the session.
    /// The pinned wire has no field for the origin and no action for a hover,
    /// a command, a size, a visibility or a text layout.
    pub(crate) fn to_action(
        &self,
        op_seq: u64,
        event_id: String,
        lease_id: String,
    ) -> Result<wire::Action> {
        let (kind, point) = match self.kind {
            EventKind::Click => (wire::ActionKind::Click, None),
            EventKind::Key => (wire::ActionKind::Key, None),
            EventKind::Scroll { x, y } => {
                let at = wire::Point {
                    x: f64::from(x),
                    y: f64::from(y),
                };
                (wire::ActionKind::Scroll, Some(at))
            }
            other => return Err(Error::NoAction(other.name())),
        };
        let mut action = wire::Action {
            op_seq: wire::Counter(op_seq),
            event_id,
            after_local_seq: wire::Counter(0),
            pub_rev: wire::Counter(self.pub_rev),
            generation: wire::Counter(self.generation),
            lease_id,
            target: self.target,
            kind,
            data: wire::ActionData {
                key: self.key.clone(),
                text: None,
                point,
                value: None,
                row_key: None,
                permissions: Vec::new(),
            },
            digest: wire::bytes_digest(b""),
        };
        action.digest = wire::canonical_digest(&action, "digest")?;
        action.validate()?;
        Ok(action)
    }
}

/// Bounded queue of routed events.
#[derive(Debug, Default)]
pub(crate) struct EventQueue {
    events: VecDeque<ModEvent>,
    dropped: u64,
}

impl EventQueue {
    /// Queues `event` unless the queue is full; a state takes the place of
    /// the queued one of its node, after what happened since. Returns
    /// whether it was queued.
    pub(crate) fn push(&mut self, event: ModEvent) -> bool {
        if let Some(state) = event.kind.state() {
            self.events
                .retain(|e| e.target != event.target || e.kind.state() != Some(state));
        }
        if self.events.len() >= EVENT_CAPACITY {
            self.dropped = self.dropped.saturating_add(1);
            return false;
        }
        self.events.push_back(event);
        true
    }

    /// Everything queued, oldest first.
    pub(crate) fn drain(&mut self) -> Vec<ModEvent> {
        self.events.drain(..).collect()
    }

    pub(crate) fn len(&self) -> usize {
        self.events.len()
    }

    pub(crate) fn dropped(&self) -> u64 {
        self.dropped
    }
}
