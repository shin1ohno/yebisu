//! What an interruption has cost: its gap, what is known again after it, and
//! then the events that waited behind it.

use super::{
    overlap::{Overlap, Tail, Text},
    screen::Screen,
    terminal::{Desk, Tracked},
};
use crate::core::paint::{Drawing, plain};
use yebisu_recall::model::{Event, Gap, GapCause, Moment, PaintReason};

/// A terminal attached so many milliseconds after it was made has shown nobody
/// anything before.
pub(super) const PROMPT: u64 = 10;

/// An interruption that has not been accounted for yet.
pub(super) struct Lost {
    pub cause: GapCause,
    pub from: Moment,
    /// What was recorded last; `None` when nothing was.
    pub tail: Option<Tail>,
    /// What the stream drew when it was interrupted, not recorded so far.
    pub drawn: Option<Vec<u8>>,
}

impl Lost {
    /// Everything since `from`, with nothing recorded to join it to.
    pub fn unseen(from: Moment) -> Self {
        Self {
            cause: GapCause::BeforeRecording,
            from,
            tail: None,
            drawn: None,
        }
    }
}

/// Line feeds seen, to hold against the core's own count.
#[derive(Default)]
pub(super) struct Count {
    /// At most so many: in text that came back from history a wrapped row
    /// counts as one.
    pub most: u64,
    /// The count covers the program's whole life, and no loss was declared.
    pub whole: bool,
}

/// What a paint means after what was recorded before it.
struct Account {
    gap: Option<Gap>,
    reason: PaintReason,
    /// Rows of its history that are recorded already.
    known: usize,
    count: Count,
}

impl Tracked {
    /// The core's drawing takes the place of the screen. What was lost before
    /// it is accounted for here.
    pub fn settle(&mut self, desk: &mut Desk<'_>, paint: &[u8]) {
        let mut screen = Screen::new(self.size.0, self.size.1);
        screen.feed(paint);
        let drawing = Drawing::read(paint);
        let sure = self.sure();
        let lost = self.lost.get_or_insert(Lost {
            cause: GapCause::LinkLost,
            ..Lost::unseen(sure)
        });
        let mut theirs = Text::default();
        if lost.tail.is_some() || lost.drawn.is_some() {
            (0..drawing.history()).for_each(|row| theirs.row(&drawing.row(row)));
            screen.draw(&mut theirs);
        }
        let drawn = lost.drawn.clone();
        // Every character in it counts: a program that forges a drawing can wipe
        // what it wrote there itself.
        let drawn = drawn.filter(|drawn| !theirs.joined().contains(&plain(drawn)));
        let account = self.account(desk, &mut screen, &drawing, &theirs);
        let interrupted = drawn.map(|bytes| Event::Paint {
            reason: PaintReason::FellBehind,
            bytes,
        });
        let paint = Event::Paint {
            reason: account.reason,
            bytes: drawing.without(account.known),
        };
        let paints = interrupted.into_iter().chain([paint]);
        if self.close(desk, account.gap, paints).is_some() {
            self.is_painted(account.count);
            self.redrawn(screen, self.sure());
            self.pass_on(desk);
            // One comparison comes in any case. It says that the terminal was
            // still watched after its last output, without which the next
            // recorder cannot tell whether there was more.
            self.touched = true;
        }
    }

    /// Weighs a paint against what was recorded before it.
    fn account(
        &self,
        desk: &Desk<'_>,
        screen: &mut Screen,
        drawing: &Drawing<'_>,
        theirs: &Text,
    ) -> Account {
        // As late as its event, also when the clock was set back.
        let to = desk.at.max(self.last);
        // Rows above the cursor have ended, each in a line feed or in a wrap.
        let ended = drawing.history() + screen.cursor();
        let (cause, from, tail) = match &self.lost {
            Some(lost) => (lost.cause, lost.from.min(to), lost.tail.as_ref()),
            None => (GapCause::LinkLost, self.sure().min(to), None),
        };
        let gap = |lines| Gap {
            cause,
            from,
            to,
            lines,
        };
        let Some(tail) = tail else {
            // Seen from the start, and no row has left the screen yet: of those
            // that have, the core forgets some, and nobody knows how many it
            // keeps when each cell has a colour of its own. A full screen hides
            // what is behind it, and a paint that never came everything.
            let whole = self.is_prompt(desk, screen)
                && drawing.is_whole()
                && drawing.history() == 0
                && !screen.is_full_screen();
            return Account {
                gap: (!whole).then(|| gap(None)),
                reason: PaintReason::Attached,
                known: 0,
                count: Count {
                    most: ended as u64,
                    whole,
                },
            };
        };
        let found = tail.find(theirs);
        let most = self.count.most + ended.saturating_sub(found.last + tail.below) as u64;
        let nothing = drawing.is_whole() && self.is_untouched(desk, found, cause, from, most);
        Account {
            gap: Some(gap(nothing.then_some(0))),
            reason: match cause {
                GapCause::FellBehind => PaintReason::FellBehind,
                _ => PaintReason::AttachedAgain,
            },
            known: found.known.min(drawing.history()),
            count: Count {
                most,
                whole: self.count.whole && nothing,
            },
        }
    }

    /// Whether the program had shown nothing yet when the core drew `screen`, or
    /// only this for lack of time. The core notes the time before it starts the
    /// program, which takes a while.
    fn is_prompt(&self, desk: &Desk<'_>, screen: &mut Screen) -> bool {
        let Some(noted) = self.prompt else {
            return false;
        };
        let made = self.pid.and_then(desk.shared.made);
        // A moment before that says that the clock was set back.
        let soon = |made: Moment| desk.at >= made && desk.at.since(made) <= PROMPT;
        soon(made.unwrap_or(noted).max(noted))
            || (screen.rows().iter().all(String::is_empty)
                && self.pid.is_some_and(desk.shared.silent))
    }

    /// Whether certainly nothing was printed since `from`. An overlap alone does
    /// not say so: it misses what was drawn and wiped, and what a restarting
    /// core has dropped from the middle of its history.
    pub fn is_untouched(
        &self,
        desk: &Desk<'_>,
        found: Overlap,
        cause: GapCause,
        from: Moment,
        most: u64,
    ) -> bool {
        // A core that drew instead of passing output on had output.
        found.same
            && cause != GapCause::FellBehind
            && self.is_still(desk, from)
            && !self
                .counted(desk)
                .is_some_and(|counted| self.count.whole && counted.printed > most)
    }

    /// Whether the kernel says that nobody has written to the terminal since `from`.
    pub fn is_still(&self, desk: &Desk<'_>, from: Moment) -> bool {
        !desk.shared.was_set_back_after(from)
            && self
                .pid
                .is_some_and(|pid| (desk.shared.still)(pid, from, desk.shared.wall()))
    }

    /// Records the open interruption, what is known again after it, and what
    /// waited behind it. `None` when the sink refused any of that: then the
    /// interruption is open as before.
    pub fn close(
        &mut self,
        desk: &mut Desk<'_>,
        gap: Option<Gap>,
        paints: impl IntoIterator<Item = Event>,
    ) -> Option<Lost> {
        let lost = self.lost.take()?;
        let later = std::mem::take(&mut self.later);
        let now = desk.at;
        if self.fresh && self.end.is_some() {
            // One that has ended is recorded at the time it ran.
            desk.at = self.created.min(now);
        }
        let known = !self.fresh || self.introduce(desk);
        desk.at = now;
        let kept = known
            && gap.is_none_or(|gap| self.gap(desk, gap))
            && self.put_size(desk)
            && paints
                .into_iter()
                .chain(later)
                .all(|event| self.write(desk, event));
        if kept {
            return Some(lost);
        }
        // The refusal has opened an interruption; the older one covers it.
        self.lost = Some(lost);
        None
    }

    /// Declares an interruption that goes on: up to now nobody will ever know
    /// what it has cost. False when that was not kept.
    pub fn so_far(&mut self, desk: &mut Desk<'_>, paint: Option<Event>) -> bool {
        self.up_to_now(desk, None, paint)
    }

    /// The same with the lines that are known to be lost.
    pub fn up_to_now(
        &mut self,
        desk: &mut Desk<'_>,
        lines: Option<u64>,
        paint: Option<Event>,
    ) -> bool {
        let to = desk.at.max(self.last);
        let Some(lost) = &mut self.lost else {
            return true;
        };
        let gap = Gap {
            cause: lost.cause,
            from: lost.from.min(to),
            to,
            lines,
        };
        let drawn = lost.drawn.take().map(|bytes| Event::Paint {
            reason: PaintReason::FellBehind,
            bytes,
        });
        self.count.whole = false;
        self.prompt = None;
        let Some(lost) = self.close(desk, Some(gap), drawn.into_iter().chain(paint)) else {
            return false;
        };
        // All that came before is declared now.
        self.heard.set(self.last);
        self.pass_on(desk);
        self.lost = Some(Lost {
            from: self.last,
            ..lost
        });
        true
    }

    /// The same for one that is over.
    pub fn declare(&mut self, desk: &mut Desk<'_>) {
        if self.so_far(desk, None) {
            self.lost = None;
        }
    }
}
