//! The lines of a stretch of a recording that follow those of the segments
//! before it, each once.

use crate::{Error, Result, store::reader::Recorded};
use yebisu_recall::{
    extract::{Extractor, Line},
    model::{Event, Moment, Record, TerminalUid},
    segment::Segment,
};

/// How long a screen that nobody draws on is taken to stand still: every line on
/// it is written then, also one that seemed to grow.
const STANDS: u64 = 10_000;
/// An extractor that begins anew reads at least this much of the segment before:
/// that long, and that many bytes of its entries.
/// Segments of a program that prints flat out are short, so there may be several.
const MOST: usize = 4;
const BEFORE_MS: u64 = 120_000;
const BEFORE: u64 = 1 << 20;

/// Turns segments that follow one another into lines.
pub(crate) struct Lines {
    extractor: Extractor,
    pub record: Option<Record>,
    /// When the last entry was.
    at: Moment,
    /// The program ended, and nothing was drawn since.
    ended: bool,
    /// What was there before this moment is only followed, to know the screen.
    near: Moment,
}

impl Lines {
    /// Begins with segment `index`: what those before it said is written already.
    /// `until` is what [`stands_until`] said of the last of them, if nothing
    /// followed it then. `read` gives a segment, and `None` for one that is gone:
    /// then some lines come twice, which is better than none.
    pub fn from(
        uid: TerminalUid,
        index: u32,
        until: Option<Moment>,
        read: impl Fn(u32) -> Result<Option<Segment>>,
    ) -> Result<Self> {
        let mut before: Vec<Segment> = Vec::new();
        for index in (0..index).rev().take(MOST) {
            let Some(segment) = read(index)? else {
                break;
            };
            let head = segment.head();
            let since = head.keys.first().map_or(head.first.at, |key| key.at);
            let enough = head.last.at.since(since) >= STANDS;
            before.push(segment);
            if enough {
                break;
            }
        }
        let mut lines = Self {
            extractor: Extractor::new(uid),
            record: None,
            at: Moment(0),
            ended: false,
            near: before.first().map_or(Moment(0), |last| {
                Moment(last.head().last.at.0.saturating_sub(BEFORE_MS))
            }),
        };
        let mut key = before.last().map_or(0, near_the_end);
        while let Some(segment) = before.pop() {
            lines.take(&segment, key, &|| true, &mut |_| {});
            key = 0;
        }
        lines.close(until, &mut |_| {});
        Ok(lines)
    }

    pub fn read(&mut self, segment: &Segment, sink: &mut impl FnMut(Line)) {
        self.read_while(segment, &|| true, sink);
    }

    /// The same, or a part of it once `goes_on` is false.
    fn read_while(
        &mut self,
        segment: &Segment,
        goes_on: &dyn Fn() -> bool,
        sink: &mut impl FnMut(Line),
    ) {
        self.take(segment, 0, goes_on, sink);
    }

    fn take(
        &mut self,
        segment: &Segment,
        key: usize,
        goes_on: &dyn Fn() -> bool,
        sink: &mut impl FnMut(Line),
    ) {
        let entries = match segment.head().keys.get(key) {
            Some(point) if key > 0 => {
                // A keyframe does not say for which size it was drawn.
                let before = segment.entries().map_while(Result::ok);
                let before = before.take_while(|entry| entry.seq < point.seq);
                let sizes = before.filter(|entry| matches!(entry.event, Some(Event::Size { .. })));
                if let Some(size) = sizes.last().and_then(|entry| entry.known()) {
                    self.extractor.skim(&size);
                }
                segment.entries_from(key)
            }
            _ => segment.entries(),
        };
        // Its entries were checked when it was unpacked; one of a newer version is
        // left out.
        for entry in entries
            .map_while(Result::ok)
            .filter_map(|entry| entry.known())
        {
            if !goes_on() {
                return;
            }
            if entry.at < self.near {
                self.extractor.skim(&entry);
            } else {
                self.extractor.feed(&entry, sink);
            }
            self.at = entry.at;
            match entry.event {
                Event::Record(record) => self.record = Some(*record),
                Event::Ended { .. } => self.ended = true,
                Event::Output(_) | Event::Paint { .. } => self.ended = false,
                _ => {}
            }
        }
    }

    /// Hands out everything but what may still grow, at the end of a segment:
    /// whoever begins with the next one hands out the rest, and nothing twice. All
    /// of it when the program ended, or nothing changed the screen until `until`.
    pub fn close(&mut self, until: Option<Moment>, sink: &mut impl FnMut(Line)) {
        if self.ended {
            self.extractor.flush(self.at, sink);
        } else {
            self.extractor.publish(until.unwrap_or(self.at), sink);
        }
    }
}

/// Until when the screen is taken to stand still after a segment that nothing
/// followed.
pub(crate) fn stands_until(segment: &Segment) -> Moment {
    segment.head().last.at.plus(STANDS)
}

/// The keyframe from which on a segment tells enough of its end.
fn near_the_end(segment: &Segment) -> usize {
    let head = segment.head();
    let Some(newest) = head.keys.last() else {
        return 0;
    };
    let enough = |key: &&yebisu_recall::segment::KeyPoint| {
        head.last.at.since(key.at) >= BEFORE_MS && key.offset + BEFORE <= newest.offset
    };
    head.keys.iter().rposition(|key| enough(&key)).unwrap_or(0)
}

/// What a terminal showed that is in no index file yet.
pub(crate) struct Rest<'a> {
    recorded: &'a Recorded,
    /// The last segment whose text is in a file, and until when its screen was
    /// taken to stand still.
    covered: Option<(u32, Option<Moment>)>,
}

impl<'a> Rest<'a> {
    pub fn new(recorded: &'a Recorded, covered: Option<(u32, Option<Moment>)>) -> Self {
        Self { recorded, covered }
    }

    /// Every such line up to `now`, and the terminal's record if it was read. It
    /// ends with an error soon after `goes_on` is false.
    pub fn lines(
        &self,
        now: Moment,
        goes_on: &dyn Fn() -> bool,
        sink: &mut impl FnMut(Line),
    ) -> Result<Option<Record>> {
        let recorded = self.recorded;
        let is_new = |index: &u32| self.covered.is_none_or(|(covered, _)| *index > covered);
        let unfinished = recorded.unfinished()?;
        // Listed after that was read, so one that was closed meanwhile is among them.
        let segments = recorded.segments_now()?;
        let new: Vec<u32> = segments.iter().copied().filter(is_new).collect();
        let unfinished = unfinished.filter(|(index, _)| !segments.contains(index));
        let until = self.covered.and_then(|(_, until)| until);
        if new.is_empty() && unfinished.is_none() && (until.is_some() || recorded.meta.ended) {
            return Ok(None);
        }
        let first = self.covered.map_or(0, |(covered, _)| covered + 1);
        let mut lines = Lines::from(recorded.uid, first, until, |index| {
            // One that does not read is as good as gone; `verify` says it.
            Ok(recorded.decoded(index).ok())
        })?;
        for index in new {
            if !goes_on() {
                return Err(Error::Unwanted);
            }
            if let Ok(segment) = recorded.decoded(index) {
                lines.read_while(&segment, goes_on, sink);
            }
        }
        if let Some((_, plain)) = unfinished {
            lines.read_while(&Segment::decode(&plain)?, goes_on, sink);
        }
        if !goes_on() {
            return Err(Error::Unwanted);
        }
        // While the clock is behind the recording, how long the screen has stood does
        // not show. What is on it now is wanted now.
        let until = if lines.at > now {
            lines.at.plus(STANDS)
        } else {
            now
        };
        lines.close(Some(until), sink);
        Ok(lines.record)
    }
}
