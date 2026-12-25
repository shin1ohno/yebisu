//! When the screen changes, from the entries alone: an emulator tells it
//! better and takes twenty times as long.

use crate::{
    model::{Event, Moment, PaintReason},
    screen::UPDATE_MS,
    tap::{END_UPDATE, fitting_size},
};
use memchr::memmem;

/// The number of the mode for synchronized updates.
const UPDATE_MODE: &[u8] = b"2026";

#[derive(Default)]
pub(super) struct Sight {
    size: Option<(u16, u16)>,
    /// When the program last may have begun an update that it has not ended.
    /// Any 2026 counts, a date too: at worst the screen is said to stand still
    /// a little later than it does.
    update: Option<Moment>,
    /// The end of the last output: a sequence can go on in the next one.
    tail: Vec<u8>,
}

impl Sight {
    pub fn at_size(cols: u16, rows: u16) -> Self {
        Self {
            size: Some((cols, rows)),
            ..Self::default()
        }
    }

    pub fn size(&self) -> Option<(u16, u16)> {
        self.size
    }

    /// Whether `event` changes the screen. The first size is no change.
    /// Output inside an update counts when it arrives, as well.
    pub fn changes(&mut self, event: &Event) -> bool {
        match event {
            Event::Output(bytes) => !bytes.is_empty(),
            Event::Paint { reason, .. } => *reason != PaintReason::Keyframe,
            Event::Size { cols, rows } => {
                let size = fitting_size(*cols, *rows);
                self.size.replace(size).is_some_and(|before| before != size)
            }
            _ => false,
        }
    }

    /// From when on the screen stands still if nothing follows `event`: an
    /// update that is not ended shows later.
    pub fn still_from(&mut self, at: Moment, event: &Event) -> Moment {
        self.update = self.update.filter(|began| at < began.plus(UPDATE_MS));
        match event {
            Event::Output(bytes) => self.read(at, bytes),
            Event::Paint { bytes, .. } => {
                self.update = None;
                self.tail.clear();
                self.read(at, bytes);
            }
            _ => {}
        }
        self.update.map_or(at, |began| began.plus(UPDATE_MS))
    }

    fn read(&mut self, at: Moment, bytes: &[u8]) {
        let whole = END_UPDATE.len();
        let joint = [&self.tail, &bytes[..bytes.len().min(whole)]].concat();
        for text in [&joint, bytes] {
            if let Some(last) = memmem::find_iter(text, UPDATE_MODE).last() {
                let to = text.get(..last + UPDATE_MODE.len() + 1);
                let ended = to.is_some_and(|to| to.ends_with(END_UPDATE));
                self.update = (!ended).then_some(at);
            }
        }
        let end = if bytes.len() < whole { &joint } else { bytes };
        self.tail = end[end.len().saturating_sub(whole)..].to_vec();
    }
}
