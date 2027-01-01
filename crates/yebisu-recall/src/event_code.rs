//! Entries as bytes: `tag, sequence step, time step, length, payload`.
//!
//! The payload carries its length, so a reader skips a tag it does not know
//! and still finds the next entry; the unknown entry keeps its number. Facts
//! that will grow fields (records, statuses) are JSON inside their payload.
//!
//! What [`Cursor::write`] accepts, [`Cursor::read`] gives back: a file that
//! was written without an error and cannot be read is a loss nobody hears of.

mod facts;

use crate::{
    Error, Result,
    codec::{Reader, Writer},
    model::{Entry, Event, Gap, GapCause, MAX_PAYLOAD, MAX_TEXT, Moment, PaintReason},
};

const RECORD: u8 = 1;
const OUTPUT: u8 = 2;
const PAINT: u8 = 3;
const SIZE: u8 = 4;
const TITLE: u8 = 5;
const STATUS: u8 = 6;
const TURN: u8 = 7;
const FOREGROUND: u8 = 8;
const GAP: u8 = 9;
const PAUSED: u8 = 10;
const RESUMED: u8 = 11;
const ENDED: u8 = 12;
const CLOCK: u8 = 13;
const COMPARED: u8 = 14;

/// The position entries are written relative to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Cursor {
    pub at: Moment,
    /// The number the next entry has.
    pub seq: u64,
}

/// One decoded entry; `event` is `None` when a newer version wrote it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Decoded {
    pub at: Moment,
    pub seq: u64,
    pub event: Option<Event>,
}

impl Decoded {
    pub fn known(self) -> Option<Entry> {
        let Self { at, seq, event } = self;
        event.map(|event| Entry { at, seq, event })
    }
}

/// What [`Cursor::skip`] moved over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Skipped {
    /// A keyframe, which the terminal did not send.
    Keyframe,
    /// Output or another paint: this many bytes the terminal sent.
    Sent(usize),
    /// Any other event, those of a newer version included.
    Other,
}

impl Cursor {
    /// Appends `event`, `at` or later, and returns its number. An earlier
    /// moment is written as the cursor's: moments never step back. A record, a
    /// status or a foreground program above 1 MiB of JSON is written shortened,
    /// with `…` where something is missing. After an error nothing has changed.
    pub fn write(&mut self, at: Moment, event: &Event, out: &mut Vec<u8>) -> Result<u64> {
        let at = at.max(self.at);
        let step = at.since(self.at);
        let mut payload = Vec::new();
        let tag = encode(event, &mut payload)?;
        if payload.len() > MAX_PAYLOAD {
            return Err(Error::TooLarge {
                what: "event payload",
                got: payload.len() as u64,
                limit: MAX_PAYLOAD as u64,
            });
        }
        let seq = self.seq;
        *self = self.after(at)?;
        out.push(tag);
        out.number(step);
        out.bytes(&payload);
        Ok(seq)
    }

    pub fn read(&mut self, from: &mut Reader<'_>) -> Result<Decoded> {
        let (after, tag, payload) = self.frame(from)?;
        let event = decode(tag, payload)?;
        let (at, seq) = (after.at, self.seq);
        *self = after;
        Ok(Decoded { at, seq, event })
    }

    /// Moves over one entry as [`Self::read`] does, without its content.
    pub fn skip(&mut self, from: &mut Reader<'_>) -> Result<Skipped> {
        let (after, tag, payload) = self.frame(from)?;
        *self = after;
        Ok(match (tag, payload) {
            (OUTPUT, bytes) => Skipped::Sent(bytes.len()),
            (PAINT, [reason, ..]) if *reason == paint_code(PaintReason::Keyframe) => {
                Skipped::Keyframe
            }
            (PAINT, [_, bytes @ ..]) => Skipped::Sent(bytes.len()),
            _ => Skipped::Other,
        })
    }

    /// The next entry's tag and payload, and the position after it.
    fn frame<'a>(self, from: &mut Reader<'a>) -> Result<(Self, u8, &'a [u8])> {
        let tag = from.byte("event tag")?;
        let step = from.number("event time")?;
        let at = self.at.0.checked_add(step);
        let after = self.after(Moment(at.ok_or(Error::Invalid("event time"))?))?;
        let payload = from.bytes(MAX_PAYLOAD, "event payload")?;
        Ok((after, tag, payload))
    }

    /// The position after an entry at `at`.
    fn after(self, at: Moment) -> Result<Self> {
        let seq = self.seq.checked_add(1);
        let seq = seq.ok_or(Error::Invalid("event number"))?;
        Ok(Self { at, seq })
    }
}

fn encode(event: &Event, out: &mut Vec<u8>) -> Result<u8> {
    Ok(match event {
        Event::Record(record) => {
            facts::write(&**record, out)?;
            RECORD
        }
        Event::Output(bytes) => {
            out.extend_from_slice(bytes);
            OUTPUT
        }
        Event::Paint { reason, bytes } => {
            out.push(paint_code(*reason));
            out.extend_from_slice(bytes);
            PAINT
        }
        Event::Size { cols, rows } => {
            out.number(u64::from(*cols));
            out.number(u64::from(*rows));
            SIZE
        }
        Event::Title(title) => {
            out.extend_from_slice(clipped(title).as_bytes());
            TITLE
        }
        Event::Status(status) => {
            facts::write(status, out)?;
            STATUS
        }
        Event::Turn(turn) => {
            out.number(*turn);
            TURN
        }
        Event::Foreground(program) => {
            facts::write(program, out)?;
            FOREGROUND
        }
        Event::Gap(gap) => {
            out.push(cause_code(gap.cause));
            out.number(gap.from.0);
            out.number(gap.to.0);
            out.optional(gap.lines, |out, lines| out.number(lines));
            GAP
        }
        Event::Paused => PAUSED,
        Event::Resumed => RESUMED,
        Event::Ended {
            code,
            signal,
            reason,
        } => {
            out.optional(*code, |out, code| out.signed(i64::from(code)));
            out.optional(*signal, |out, signal| out.signed(i64::from(signal)));
            out.text(clipped(reason));
            ENDED
        }
        Event::Clock(was) => {
            out.number(was.0);
            CLOCK
        }
        Event::Compared { rows, differed } => {
            out.number(u64::from(*rows));
            out.number(u64::from(*differed));
            COMPARED
        }
    })
}

fn decode(tag: u8, payload: &[u8]) -> Result<Option<Event>> {
    let mut from = Reader::new(payload);
    let event = match tag {
        RECORD => Event::Record(Box::new(facts::parse(payload, "terminal record")?)),
        OUTPUT => Event::Output(payload.to_vec()),
        PAINT => {
            let reason = paint_reason(from.byte("paint reason")?)?;
            let bytes = from.take(from.remaining(), "paint")?.to_vec();
            Event::Paint { reason, bytes }
        }
        SIZE => Event::Size {
            cols: small(&mut from)?,
            rows: small(&mut from)?,
        },
        TITLE => Event::Title(
            std::str::from_utf8(payload)
                .map_err(|_| Error::Invalid("title"))?
                .to_owned(),
        ),
        STATUS => Event::Status(facts::parse(payload, "status")?),
        TURN => Event::Turn(from.number("turn")?),
        FOREGROUND => Event::Foreground(facts::parse(payload, "foreground program")?),
        GAP => Event::Gap(Gap {
            cause: cause(from.byte("gap cause")?)?,
            from: Moment(from.number("gap start")?),
            to: Moment(from.number("gap end")?),
            lines: from.optional("gap lines", |from| from.number("gap lines"))?,
        }),
        PAUSED => Event::Paused,
        RESUMED => Event::Resumed,
        ENDED => Event::Ended {
            code: from.optional("exit code", whole)?,
            signal: from.optional("exit signal", whole)?,
            reason: from.text(MAX_TEXT, "end reason")?.to_owned(),
        },
        CLOCK => Event::Clock(Moment(from.number("clock")?)),
        COMPARED => Event::Compared {
            rows: small(&mut from)?,
            differed: small(&mut from)?,
        },
        _ => return Ok(None),
    };
    Ok(Some(event))
}

fn small(from: &mut Reader<'_>) -> Result<u16> {
    from.count(usize::from(u16::MAX), "size")
        .and_then(|value| u16::try_from(value).map_err(|_| Error::Invalid("size")))
}

fn whole(from: &mut Reader<'_>) -> Result<i32> {
    i32::try_from(from.signed("exit value")?).map_err(|_| Error::Invalid("exit value"))
}

/// The longest start of `text` that fits [`MAX_TEXT`].
fn clipped(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_TEXT)]
}

const PAINTS: [PaintReason; 5] = [
    PaintReason::Attached,
    PaintReason::AttachedAgain,
    PaintReason::FellBehind,
    PaintReason::Redrawn,
    PaintReason::Keyframe,
];

const CAUSES: [GapCause; 10] = [
    GapCause::BeforeRecording,
    GapCause::RecorderDown,
    GapCause::LinkLost,
    GapCause::CoreRestarted,
    GapCause::FellBehind,
    GapCause::StorageFull,
    GapCause::Paused,
    GapCause::HostDown,
    GapCause::Unexplained,
    GapCause::ScreensOnly,
];

fn paint_code(reason: PaintReason) -> u8 {
    code(&PAINTS, reason)
}

fn paint_reason(code: u8) -> Result<PaintReason> {
    value(&PAINTS, code, "paint reason")
}

fn cause_code(cause: GapCause) -> u8 {
    code(&CAUSES, cause)
}

fn cause(code: u8) -> Result<GapCause> {
    value(&CAUSES, code, "gap cause")
}

/// The place of `wanted` in a table that lists every variant.
fn code<T: Copy + PartialEq>(table: &[T], wanted: T) -> u8 {
    table
        .iter()
        .position(|entry| *entry == wanted)
        .and_then(|at| u8::try_from(at).ok())
        .unwrap_or(u8::MAX)
}

fn value<T: Copy>(table: &[T], code: u8, what: &'static str) -> Result<T> {
    table
        .get(usize::from(code))
        .copied()
        .ok_or(Error::Invalid(what))
}

#[cfg(test)]
#[path = "event_code_tests.rs"]
mod tests;
