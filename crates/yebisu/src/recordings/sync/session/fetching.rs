//! Fetching files: which one is next, one piece after the other, and whether
//! what came is of use.
use super::{Answer, Fault, Session, queue};
use crate::recordings::{
    state::{Run, Sync},
    store::{Bad, Progress, Room, catalog::Card},
};
use std::time::Duration;
use yebisu_recall::{
    segment::{Segment, read_head},
    sync::{Ask, FileName, MAX_GET, Refusal, Tell},
};

/// Between two requests while somebody uses a terminal, at least,
const POLITE: Duration = Duration::from_millis(100);
/// and as many times as long as the last answer kept the line busy. Two hosts
/// at once each wait twice as long.
const QUIET: u32 = 4;
/// Longer than this nothing waits.
const LONGEST: Duration = Duration::from_secs(4);
/// How long an answer may keep the line busy then: what is typed waits behind it.
const BUSY: Duration = Duration::from_millis(50);
/// Bytes asked for at once then: of a line that nothing is known of, and at least.
const UNKNOWN: u32 = 32 << 10;
const LEAST: u32 = 16 << 10;

/// How fetching one file ended.
#[derive(PartialEq, Eq)]
pub(super) enum Fetched {
    Done,
    /// Something more urgent came; what is stored of it stays.
    Later,
    /// The host has it no longer: the list says more.
    Gone,
    NoRoom,
}

/// What the last answer with file data says about the line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Line {
    bytes: u32,
    load: Duration,
}

impl Line {
    /// Bytes to ask for while a terminal is in use.
    fn polite(self) -> u32 {
        if self.bytes == 0 {
            return UNKNOWN;
        }
        let load = self.load.as_micros().max(1);
        let bytes = u128::from(self.bytes) * BUSY.as_micros() / load;
        let bytes = u32::try_from(bytes).unwrap_or(MAX_GET);
        bytes.clamp(LEAST, MAX_GET)
    }

    /// How long to leave the line alone then.
    fn pause(self, lines: usize) -> Duration {
        let lines = u32::try_from(lines.max(1)).unwrap_or(1);
        (self.load * QUIET * lines).clamp(POLITE, LONGEST)
    }
}

impl<'a> Session<'a> {
    /// Finds out what to fetch, when there is nothing left of it or something
    /// new came up: that is newer than the rest and goes before it.
    pub(super) fn plan_queue(&mut self) {
        let revision = self.store.with(self.id, |shelf| shelf.revision);
        let is_busy = !self.queue.is_empty();
        if !self.is_stale && (is_busy || self.planned == revision) {
            return;
        }
        self.is_stale = false;
        let now = self.host_now();
        let report = self.report.as_deref();
        let planned = self.store.with(self.id, |shelf| {
            let queue = queue::plan(shelf, report, now, &self.skip);
            let items = queue.iter().filter_map(|name| shelf.catalog.item(name));
            let left = items.map(|item| item.len - item.stored.min(item.len)).sum();
            (queue, left)
        });
        let (queue, left): (_, u64) = planned.unwrap_or_default();
        self.queue = queue;
        self.planned = revision;
        let done = if is_busy { self.progress.0 } else { 0 };
        self.progress = (done, done.saturating_add(left));
        // Room may have been made since.
        self.full = false;
        if left > 0 {
            self.show_progress(true);
        }
    }

    fn show_progress(&mut self, at_once: bool) {
        if !at_once && self.told.elapsed() < Duration::from_millis(100) {
            return;
        }
        let (done, total) = self.progress;
        self.say(Sync::Syncing {
            done,
            total: total.max(done),
        });
        self.touch();
    }

    /// Lets a terminal that is in use have the network first. Returns how much
    /// to ask for.
    fn be_polite(&self) -> u32 {
        if !self.shared.plan(|plan| plan.in_use()) {
            return MAX_GET;
        }
        let lines = self.shared.plan(|plan| plan.lines.len());
        self.shared.wait(self.line.pause(lines), |plan| {
            let wanted = plan
                .host(self.target)
                .is_none_or(|one| !one.wishes.is_empty());
            (plan.closed || plan.run == Run::Off || wanted).then_some(())
        });
        self.line.polite()
    }

    /// Whether something comes before the next piece of a file that nobody waits
    /// for. A file can be a gigabyte.
    fn must_turn(&self) -> bool {
        let turn = self.began.elapsed();
        self.listed.elapsed() > self.relist()
            || self
                .shared
                .plan(|plan| plan.should_yield(self.target, false, turn))
            || self.wish().is_some()
    }

    pub(super) fn fetch(&mut self, name: &FileName, asked: bool) -> Result<Fetched, Fault> {
        let fetched = self.fetch_once(name, asked);
        if matches!(fetched, Err(Fault::Disk)) && self.store.was_full() {
            // The iPad is fuller than it said. What is older goes, once.
            return self.fetch_once(name, asked);
        }
        fetched
    }

    fn fetch_once(&mut self, name: &FileName, asked: bool) -> Result<Fetched, Fault> {
        let item = self
            .store
            .with(self.id, |shelf| shelf.catalog.item(name).copied());
        let Some(item) = item.flatten() else {
            return Ok(Fetched::Done);
        };
        let keep = self
            .shared
            .plan(|plan| plan.open.iter().map(|open| open.uid).collect::<Vec<_>>());
        let room = Room {
            host: self.id,
            name,
            len: item.len - item.stored.min(item.len),
            to: item.to,
            now: crate::recordings::shared::now(),
            asked,
            keep: &keep,
        };
        if !self.store.make_room(&room)? {
            return Ok(Fetched::NoRoom);
        }
        // One that had to wait goes on without being read again.
        let begun = self.begun.take_if(|one| one.is_of(name));
        let mut download = match begun.filter(|one| one.goes_on()) {
            Some(download) => download,
            None => match self.store.fetch(self.id, name)? {
                Some(download) => download,
                None => return Ok(Fetched::Done),
            },
        };
        if asked {
            self.progress = (download.done(), download.len());
        }
        loop {
            let mut most = MAX_GET;
            if !asked {
                most = self.be_polite();
                if self.must_turn() {
                    self.begun = Some(download);
                    return Ok(Fetched::Later);
                }
            }
            let (offset, len) = download.wanted();
            let get = Ask::Get {
                name: name.clone(),
                offset,
                len: len.min(most),
            };
            let bytes = match self.client.ask(&get, self.stop)? {
                Answer::Data(bytes) => bytes,
                Answer::Tell(Tell::Refused {
                    why: Refusal::NotFound,
                }) => {
                    // Named by the list, and gone: once is a race, for ever is
                    // a broken host.
                    self.count_wrong(name);
                    return Ok(Fetched::Gone);
                }
                Answer::Tell(Tell::Refused { .. }) => {
                    self.count_wrong(name);
                    return Ok(Fetched::Done);
                }
                Answer::Tell(_) => return Err(Fault::Damaged),
            };
            self.line = Line {
                bytes: u32::try_from(bytes.len()).unwrap_or(MAX_GET),
                load: self.client.load(),
            };
            let progress = download.push(&bytes)?;
            self.progress.0 += bytes.len() as u64;
            self.show_progress(false);
            match progress {
                Progress::More => {}
                Progress::Whole(content) => {
                    drop(download);
                    self.arrived(name, content.as_deref())?;
                    return Ok(Fetched::Done);
                }
                Progress::Wrong => {
                    self.count_wrong(name);
                    return Ok(Fetched::Done);
                }
                Progress::Gone => return Ok(Fetched::Done),
            }
        }
    }

    /// A file that did not come as it was announced.
    fn count_wrong(&mut self, name: &FileName) {
        self.store.missed(self.id, name);
        self.planned = None;
    }

    /// A file is here, and what the host announced. One that does not read is not
    /// fetched again: the same would come.
    fn arrived(&mut self, name: &FileName, content: Option<&[u8]>) -> Result<(), Fault> {
        match name {
            FileName::Index { id } => {
                let library = &self.shared.hunt.library;
                // It says what is wrong with it.
                let _ = library.look(self.shared, self.store, self.id, *id);
                self.settle()?;
            }
            FileName::Segment { .. } => {
                if let Some(bad) = self.check(name, content) {
                    self.store.unread(self.id, name, bad)?;
                }
            }
        }
        self.touch();
        Ok(())
    }

    /// Whether a segment is the one it was announced as. The first of each
    /// terminal also tells its name.
    fn check(&mut self, name: &FileName, content: Option<&[u8]>) -> Option<Bad> {
        let (FileName::Segment { uid, index }, Some(content)) = (name, content) else {
            // One of several pieces is checked when it is read.
            return None;
        };
        let head = match read_head(content) {
            Ok((head, _)) => head,
            Err(error) => return Some(Bad::of_content(&error)),
        };
        if (head.uid, head.index, head.host) != (*uid, *index, self.id) {
            return Some(Bad::Unreadable);
        }
        if !self.learned.insert(*uid) {
            return None;
        }
        let segment = match Segment::decode(content) {
            Ok(segment) => segment,
            Err(error) => return Some(Bad::of_content(&error)),
        };
        let card = Card::of(&segment);
        self.store.learn(self.id, |catalog| {
            let Some(terminal) = catalog.terminals.get_mut(uid) else {
                return false;
            };
            let known = terminal.card.as_ref().map(|card| card.seen);
            let newer = known.is_none_or(|seen| seen < card.seen);
            if newer {
                terminal.card = Some(card);
            }
            newer
        });
        None
    }
}

#[cfg(test)]
#[path = "fetching_tests.rs"]
mod tests;
