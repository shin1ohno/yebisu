//! What leaving the screen does to an attempt. yebisu drops marked text then, and a
//! telephone call in the middle of a gesture is no fault of its.
use super::Session;
use crate::{
    catalog::Gesture,
    checks::Verdict,
    event::{Event, Phase},
};

/// Why a claim is open after such an attempt.
pub(super) const LEFT: &str = "the app had left the screen";

impl Session {
    /// A failure that only shows that marked text was dropped while yebisu was not
    /// on the screen decides nothing, unless the gesture asks for that. What a host
    /// received then counts as ever.
    pub(super) fn excuse(&self, gesture: &Gesture, verdict: &mut Verdict) {
        let Verdict::Fail { at, .. } = verdict else {
            return;
        };
        if at.is_empty() || !at.iter().all(|seq| self.dropped_away(*seq)) || asks_to_leave(gesture)
        {
            return;
        }
        *verdict = Verdict::Undecided {
            why: LEFT.to_owned(),
            at: std::mem::take(at),
        };
    }

    /// Whether the event `seq` of this attempt dropped marked text while yebisu was
    /// not on the screen.
    fn dropped_away(&self, seq: u64) -> bool {
        let mut so_far = self.record[self.start..].iter().rev();
        let dropped = so_far.find(|event| event.seq <= seq);
        if !dropped.is_some_and(|one| one.seq == seq && matches!(one.event, Event::Discard { .. }))
        {
            return false;
        }
        so_far
            .find_map(|event| match event.event {
                Event::Lifecycle { phase, .. } => {
                    Some(!matches!(phase, Phase::Active | Phase::Foreground))
                }
                Event::Launch { .. } => Some(false),
                _ => None,
            })
            .unwrap_or(false)
    }
}

/// Whether a claim, a question or a cue of the gesture is about the screen being
/// left: as a pattern or as a fact.
fn asks_to_leave(gesture: &Gesture) -> bool {
    fn asks(value: &serde_json::Value) -> bool {
        match value {
            serde_json::Value::String(text) => text == "lifecycle" || text == "relaunched",
            serde_json::Value::Object(fields) => fields.values().any(asks),
            serde_json::Value::Array(values) => values.iter().any(asks),
            _ => false,
        }
    }
    serde_json::to_value(gesture).is_ok_and(|gesture| asks(&gesture))
}
