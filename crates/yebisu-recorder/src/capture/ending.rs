//! The end of a terminal: what it left when nobody watched, the two audits of
//! what was recorded, and its last event.

use super::{
    overlap::Text,
    screen::compare_text,
    terminal::{Desk, Lost, Tracked},
};
use crate::core::{
    discover::{self, Counted},
    link::Reading,
    wire::{End, ReadText, Refusal},
};
use std::time::{Duration, Instant};
use yebisu_recall::model::{Event, Gap, GapCause, MAX_PAYLOAD, Moment, PaintReason};

/// Texts read from a core at one time; each is taken from its disk.
const AT_ONCE: usize = 2;
/// How long the core gets to answer, and to write its registry.
const ANSWER: Duration = Duration::from_secs(10);
const REGISTRY: Duration = Duration::from_secs(2);

/// What is still to be done once the program has ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Rest {
    /// The core still has its text, or its last screen to compare with.
    Unread,
    Asked(Instant),
    /// The core has forgotten it.
    Gone,
    /// All there is has been recorded; the core's count may still differ.
    /// `compared`: the last screens were.
    Read {
        since: Instant,
        compared: bool,
    },
}

impl Rest {
    /// The connection ended: an open question will not be answered.
    pub fn interrupt(&mut self) {
        if let Self::Asked(_) = self {
            *self = Self::Unread;
        }
    }

    fn read(compared: bool) -> Self {
        Self::Read {
            since: Instant::now(),
            compared,
        }
    }
}

impl Tracked {
    /// Brings an ended terminal to its last event, as far as possible now.
    pub fn advance(&mut self, desk: &mut Desk<'_>) {
        // After a refused attach the word on its end follows within a moment.
        if self.end.is_none() || self.main.is_some() || self.is_asking() {
            return;
        }
        desk.at = self.ended_at(desk);
        match self.rest {
            Rest::Unread => self.read_rest(desk),
            // `conclude` declares what this leaves open.
            Rest::Asked(since) if since.elapsed() > ANSWER => self.rest = Rest::read(false),
            Rest::Asked(_) => {}
            Rest::Gone => {
                self.rest = Rest::read(false);
                self.declare(desk);
                self.advance(desk);
            }
            Rest::Read { since, .. } => match self.counted(desk) {
                Some(counted) if counted.running && since.elapsed() < REGISTRY => {}
                counted => {
                    self.audit(desk, counted.filter(|counted| !counted.running));
                    self.conclude(desk);
                }
            },
        }
    }

    fn read_rest(&mut self, desk: &mut Desk<'_>) {
        let Some(core) = desk.core.filter(|_| *desk.reading < AT_ONCE) else {
            return;
        };
        let reading = if self.lost.is_some() || self.screen.is_none() {
            Reading::Leftover
        } else {
            Reading::Last
        };
        if core.read(&self.address, reading).is_ok() {
            *desk.reading += 1;
            self.rest = Rest::Asked(Instant::now());
        }
    }

    pub fn read(
        &mut self,
        desk: &mut Desk<'_>,
        reading: Reading,
        result: Result<ReadText, Refusal>,
    ) {
        if !matches!(self.rest, Rest::Asked(_)) {
            return;
        }
        // What is found out now was true when it ended.
        desk.at = self.ended_at(desk);
        // A sink that refuses any of it sets this back to unread.
        self.rest = Rest::read(reading == Reading::Last && result.is_ok());
        match (reading, result) {
            (Reading::Leftover, Ok(read)) => self.leftover(desk, &read),
            (Reading::Last, Ok(read)) => self.last_screen(desk, &read.text),
            // Removed as it ended (`--rm`). What was recorded stands.
            (Reading::Last, Err(_)) => {}
            (Reading::Leftover, Err(_)) => self.rest = Rest::Gone,
        }
        self.advance(desk);
    }

    /// When the program ended, by the core's word.
    fn ended_at(&self, desk: &Desk<'_>) -> Moment {
        self.end
            .as_ref()
            .and_then(|(end, _)| end.finished_ms)
            .map_or(desk.at, |ms| Moment(ms).min(desk.at))
    }

    /// The text of a terminal whose end nobody watched.
    fn leftover(&mut self, desk: &mut Desk<'_>, read: &ReadText) {
        let lines: Vec<&str> = read.text.lines().collect();
        let mut theirs = Text::default();
        lines.iter().for_each(|line| theirs.row(line));
        let to = desk.at;
        let lost = self.lost.take();
        let Lost { cause, from, tail } = lost.unwrap_or(Lost {
            cause: GapCause::BeforeRecording,
            from: self.created,
            tail: None,
        });
        let (known, whole) = match &tail {
            Some(tail) => {
                let found = tail.find(&theirs, true);
                (found.known, found.proven && read.complete)
            }
            // The core says whether it still has every line, but not whether
            // some were erased; its count does.
            None => {
                let printed = self.counted(desk).map(|counted| counted.printed);
                let all = printed.is_some_and(|printed| printed <= lines.len() as u64);
                (0, read.complete && all)
            }
        };
        self.count.whole = false;
        let gap = Gap {
            cause,
            from: from.min(to),
            to,
            lines: whole.then_some(0),
        };
        // Lines already recorded are left out, but the last screen stays whole.
        let screen = lines.len().saturating_sub(usize::from(self.size.1));
        let start = known.min(screen);
        let reason = match &tail {
            Some(_) => PaintReason::AttachedAgain,
            None => PaintReason::Attached,
        };
        let bytes = typed(&lines[start..]);
        let kept = self.gap(desk, gap)
            && self.put_size(desk)
            && (known == lines.len() || self.put(desk, Event::Paint { reason, bytes }));
        if kept {
            self.shown = true;
        } else {
            // The refusal has opened an interruption; the older one covers it.
            self.lost = Some(Lost { cause, from, tail });
        }
    }

    /// Says that nobody will ever know what an open interruption has cost, or
    /// what a terminal showed that nobody saw.
    pub fn declare(&mut self, desk: &mut Desk<'_>) {
        if self.lost.is_none() && !self.shown {
            self.unseen();
        }
        let Some(lost) = self.lost.take() else {
            return;
        };
        self.count.whole = false;
        let gap = Gap {
            cause: lost.cause,
            from: lost.from.min(desk.at),
            to: desk.at,
            lines: None,
        };
        if self.gap(desk, gap) {
            self.shown = true;
        } else {
            // It has to be said later; the older interruption covers the new one.
            self.lost = Some(lost);
        }
    }

    /// Compares the last screens.
    fn last_screen(&mut self, desk: &mut Desk<'_>, text: &str) {
        let Some(ours) = &mut self.screen else {
            return;
        };
        let (rows, differed) = compare_text(&ours.rows(), text);
        desk.count(|c| &c.compared);
        self.put(desk, Event::Compared { rows, differed });
        if differed > 0 && !self.resized {
            desk.count(|c| &c.differed);
            self.count.whole = false;
            let to = desk.at;
            let gap = Gap {
                cause: GapCause::Unexplained,
                from: self.verified.min(to),
                to,
                lines: None,
            };
            let lines: Vec<&str> = text.lines().collect();
            let paint = Event::Paint {
                reason: PaintReason::AttachedAgain,
                bytes: typed(&lines),
            };
            if self.gap(desk, gap) {
                self.put(desk, paint);
            }
        }
    }

    /// The core's own count of what the program printed.
    fn counted(&self, desk: &Desk<'_>) -> Option<Counted> {
        let state = &desk.core?.session.state;
        // Private to the core and gone or changed at its will: no count, no audit.
        discover::counted(state, &self.address, self.created)
            .ok()
            .flatten()
    }

    fn audit(&mut self, desk: &mut Desk<'_>, counted: Option<Counted>) {
        let compared = matches!(self.rest, Rest::Read { compared: true, .. });
        match counted.filter(|_| self.count.whole) {
            Some(counted) if counted.printed > self.count.most => {
                let to = desk.at;
                let gap = Gap {
                    cause: GapCause::Unexplained,
                    from: self.created.min(to),
                    to,
                    lines: Some(counted.printed - self.count.most),
                };
                self.gap(desk, gap);
            }
            Some(_) => {}
            // Nothing could be held against the recording, and it says so.
            None if !compared => {
                let nothing = Event::Compared {
                    rows: 0,
                    differed: 0,
                };
                self.put(desk, nothing);
            }
            None => {}
        }
    }

    /// Writes the end of the program, once.
    pub fn conclude(&mut self, desk: &mut Desk<'_>) {
        let Some((end, last)) = self.end.clone() else {
            return;
        };
        // Whatever happened, no terminal ends with a question open.
        if self.lost.is_some() || !self.shown {
            self.declare(desk);
        }
        // The holder died with whatever it had read and not passed on.
        if matches!(end.reason.as_str(), "holder_lost" | "stopped_by_restart")
            && self.screen.is_some()
        {
            let to = desk.at;
            let from = self.last.min(to);
            let down = desk.shared.booted.is_some_and(|booted| booted > from);
            let gap = Gap {
                cause: if down {
                    GapCause::HostDown
                } else {
                    GapCause::LinkLost
                },
                from,
                to,
                lines: None,
            };
            self.gap(desk, gap);
        }
        let ended = Event::Ended {
            code: end.exit_code,
            signal: end.signal,
            reason: end.reason,
        };
        if !self.put(desk, ended) {
            return;
        }
        self.end = None;
        self.rest = Rest::Unread;
        self.over = true;
        if last {
            // An error here only means that the sink will hear of it again:
            // after a restart it still knows the terminal as unfinished.
            let _ = desk.sink.ended(self.uid);
            self.done = true;
        }
    }

    /// The core has forgotten it.
    pub fn removed(&mut self) {
        if self.done || self.end.is_some() {
            return;
        }
        self.rest = Rest::Gone;
        let end = End {
            reason: "removed".to_owned(),
            ..End::default()
        };
        self.end = Some((end, true));
    }

    /// Another core has taken the place of the one that knew it.
    pub fn abandoned(&mut self, desk: &mut Desk<'_>) {
        self.removed();
        self.rest = Rest::Gone;
        self.advance(desk);
    }
}

/// Lines of plain text as a program would print them.
fn typed(lines: &[&str]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        if at > 0 {
            bytes.extend_from_slice(b"\r\n");
        }
        let start = bytes.len();
        bytes.extend_from_slice(line.as_bytes());
        // Text the core reads out has no control characters; if it had, they
        // would draw something it never showed.
        let clean = |byte: &u8| *byte >= 0x20 && *byte != 0x7f;
        if !bytes[start..].iter().all(clean) {
            let tail: Vec<u8> = bytes.drain(start..).filter(|b| clean(b)).collect();
            bytes.extend(tail);
        }
        if bytes.len() >= MAX_PAYLOAD - 4096 {
            break;
        }
    }
    bytes.truncate(MAX_PAYLOAD - 1);
    bytes
}
