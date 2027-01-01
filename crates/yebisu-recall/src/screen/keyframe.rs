//! A drawing with its patch and its unfinished output, as one string:
//!
//! ```text
//! ESC _ yebisu-keyframe; patch as JSON ESC \   drawing   unfinished output
//! ```
//!
//! A terminal ignores the first part and shows the drawing.

use super::{drawing, patch::Patch};
use crate::{
    model::{MAX_PAYLOAD, PaintReason},
    tap::{Observer, Tap},
};

const START: &[u8] = b"\x1b_yebisu-keyframe;";
const END: &[u8] = b"\x1b\\";

/// Above this, only the text is drawn: a paint has to fit an entry. No window
/// is that large; it takes hundreds of thousands of cells, each in a colour of
/// its own.
const MAX_BYTES: usize = MAX_PAYLOAD - 1024;

pub(super) fn write<O: Observer>(tap: &mut Tap<O>) -> Vec<u8> {
    write_within(tap, MAX_BYTES)
}

/// The text alone if everything takes more than `limit` bytes.
pub(super) fn write_within<O: Observer>(tap: &mut Tap<O>, limit: usize) -> Vec<u8> {
    exact(tap, limit).unwrap_or_else(|| {
        // At most a million cells of four bytes and little between them.
        [drawing::text(tap), tap.unfinished()].concat()
    })
}

/// `None` above `limit`; what it takes to find out stays near that as well.
fn exact<O: Observer>(tap: &mut Tap<O>, limit: usize) -> Option<Vec<u8>> {
    let drawing = drawing::everything(tap, limit)?;
    let mut copy = tap.like();
    copy.feed(&drawing);
    let mut patch = Patch::between(tap, &mut copy, limit)?;
    drop(copy);
    patch.drawn = drawing.len();
    // JSON escapes every control character, so nothing in it ends the string.
    let patch = serde_json::to_vec(&patch).ok()?;
    let bytes = [START, &patch, END, &drawing, &tap.unfinished()].concat();
    (bytes.len() <= limit).then_some(bytes)
}

impl<O: Observer> Tap<O> {
    /// The whole state as bytes. Another tap of the same size and history that
    /// [`Self::paint`]s them as a keyframe goes on from there as this one does.
    pub fn keyframe(&mut self) -> Vec<u8> {
        write(self)
    }

    /// Draws the screen anew, from a recording's `Paint`. Only our own
    /// keyframes are searched for a patch: a program can write anything.
    ///
    /// The observer is told [`Op::Reset`](crate::tap::Op::Reset) first, then
    /// whatever the drawing itself scrolls away.
    pub fn paint(&mut self, reason: PaintReason, bytes: &[u8]) {
        self.restart();
        match split(bytes).filter(|_| reason == PaintReason::Keyframe) {
            Some((patch, drawing, unfinished)) => {
                self.feed(drawing);
                patch.apply(self);
                self.feed(unfinished);
            }
            None => self.feed(bytes),
        }
    }
}

fn split(bytes: &[u8]) -> Option<(Patch, &[u8], &[u8])> {
    let rest = bytes.strip_prefix(START)?;
    let end = rest.windows(END.len()).position(|window| window == END)?;
    let patch: Patch = serde_json::from_slice(&rest[..end]).ok()?;
    let (drawing, unfinished) = rest[end + END.len()..].split_at_checked(patch.drawn)?;
    Some((patch, drawing, unfinished))
}
