//! Where a report's facts come from: the host's files, the iPad's copies, or
//! a test's vectors.

use super::{repository::Repositories, session::Session};
use crate::{
    Result,
    extract::Line,
    model::{Entry, Event, Foreground, Gap, Moment, Place, Record, Status, TerminalUid},
};

/// A terminal that existed during the night.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Known {
    pub uid: TerminalUid,
    pub record: Record,
    /// The name of the host it ran on.
    pub host: String,
}

/// What was true of a terminal when the night began.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Standing {
    pub status: Option<Box<Status>>,
    /// Since when; `None` when the terminal has no status.
    pub since: Option<Moment>,
    pub title: String,
    pub foreground: Option<Box<Foreground>>,
    /// The last entry before the night, when one was read.
    pub last: Option<Place>,
    /// It ended before the night, and nothing followed.
    pub ended: bool,
}

/// How far back [`Source::standing`] looks, in steps, for a status that was
/// set before the night and still holds.
const LOOK_BACK_MS: [u64; 4] = [3_600_000, 6 * 3_600_000, 24 * 3_600_000, 168 * 3_600_000];

/// Reading a night. An error means that a recording exists and could not be
/// read; the report then says so instead of staying silent.
pub trait Source {
    /// The terminals that existed at some moment of the night.
    fn terminals(&mut self) -> Vec<Known>;

    /// Calls `each` with every entry from `from` to `to`, both included, in
    /// order.
    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()>;

    /// The lines that first appeared in that time, in order.
    fn lines(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Line>>;

    /// The same, one by one. A program can print more in a night than fits into
    /// memory; whoever reads files does not have to keep it. After an error some
    /// may be missing.
    fn each_line(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(Line),
    ) -> Result<()> {
        self.lines(uid, from, to)?.into_iter().for_each(each);
        Ok(())
    }

    /// The rows of the screen after every entry up to `place`, compared by
    /// moment and then by number. `None` when it does not replay.
    fn screen(&mut self, place: Place) -> Option<Vec<String>>;

    /// Stretches in which the whole host was not recorded, from the
    /// recorder's journal. Terminals that existed only then are not known.
    fn unrecorded(&mut self, _from: Moment, _to: Moment) -> Vec<Gap> {
        Vec::new()
    }

    /// The records that agents kept of their sessions, as far as they are of the
    /// night and the owner lets them be read. They can end after `to`.
    fn sessions(&mut self, _from: Moment, _to: Moment) -> Vec<Session> {
        Vec::new()
    }

    /// The repositories that these folders are in, with what was made there from
    /// `from` to `to`. Who cannot ask Git says nothing of any folder.
    fn repositories(&mut self, _folders: &[String], _from: Moment, _to: Moment) -> Repositories {
        Repositories::default()
    }

    /// What held just before `at`. An index can answer this directly; the
    /// default reads backwards until it finds a status.
    fn standing(&mut self, known: &Known, at: Moment) -> Result<Standing> {
        let mut standing = Standing::default();
        // The newest stretch with any entry decides whether it had ended.
        let mut heard = false;
        let mut to = at.0;
        for back in LOOK_BACK_MS {
            let from = at.0.saturating_sub(back);
            if to == 0 || to <= known.record.created.0 {
                break;
            }
            let mut earlier = Standing::default();
            let mut found = Found::default();
            self.entries(known.uid, Moment(from), Moment(to - 1), &mut |entry| {
                earlier.take(entry, &mut found);
                earlier.last = Some(Place {
                    uid: known.uid,
                    at: entry.at,
                    seq: entry.seq,
                });
            })?;
            earlier.ended &= !heard;
            heard |= found.any;
            standing.fill(earlier, &found);
            if standing.ended || standing.since.is_some() {
                break;
            }
            to = from;
        }
        Ok(standing)
    }
}

/// Which facts a stretch mentioned at all.
#[derive(Default)]
struct Found {
    any: bool,
    title: bool,
    foreground: bool,
}

impl Standing {
    fn take(&mut self, entry: &Entry, found: &mut Found) {
        found.any = true;
        match &entry.event {
            Event::Status(status) => {
                let same = status.as_ref().map(|now| now.state.as_str())
                    == self.status.as_ref().map(|was| was.state.as_str());
                if !same || self.since.is_none() {
                    self.since = Some(entry.at);
                }
                self.status.clone_from(status);
            }
            Event::Title(title) => {
                self.title.clone_from(title);
                found.title = true;
            }
            Event::Foreground(program) => {
                self.foreground.clone_from(program);
                found.foreground = true;
            }
            Event::Ended { .. } => self.ended = true,
            Event::Output(_) | Event::Record(_) => self.ended = false,
            _ => {}
        }
    }

    /// Takes from an earlier stretch what the later ones did not say.
    fn fill(&mut self, earlier: Self, found: &Found) {
        if self.since.is_none() {
            self.since = earlier.since;
            self.status = earlier.status;
        }
        if self.title.is_empty() && found.title {
            self.title = earlier.title;
        }
        if self.foreground.is_none() && found.foreground {
            self.foreground = earlier.foreground;
        }
        self.last = self.last.or(earlier.last);
        self.ended |= earlier.ended;
    }
}
