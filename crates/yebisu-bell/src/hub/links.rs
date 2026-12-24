//! Lines about links on their way to the record. They describe what already
//! happened, so nobody waits for them: a slow disk must not delay the news of a
//! question. One writer at a time keeps their order.

use yebisu_bell_core::{id::HostId, record::Event};

/// Lines that wait. It is only that far behind when the disk hangs.
const MAX_LINES: usize = 1_024;

#[derive(Debug, Default)]
pub(super) struct LinkLines {
    waiting: Vec<Event>,
    /// Somebody writes, and comes back for more.
    writing: bool,
}

impl LinkLines {
    /// Returns whether there was room.
    pub(super) fn push(&mut self, host: HostId, up: bool) -> bool {
        let room = self.waiting.len() < MAX_LINES;
        if room {
            self.waiting.push(if up {
                Event::LinkUp { host }
            } else {
                Event::LinkDown { host }
            });
        }
        room
    }

    /// Whether lines wait that nobody writes. The caller then has to.
    pub(super) fn wants_writer(&mut self) -> bool {
        let wanted = !self.writing && !self.waiting.is_empty();
        self.writing |= wanted;
        wanted
    }

    /// The next lines for the one who writes; none ends the work.
    pub(super) fn next(&mut self) -> Vec<Event> {
        let lines = std::mem::take(&mut self.waiting);
        self.writing = !lines.is_empty();
        lines
    }
}
