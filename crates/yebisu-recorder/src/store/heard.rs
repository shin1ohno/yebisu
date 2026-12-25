//! Until when each terminal was certainly heard, kept so that the next recorder
//! can say where its gap begins, whatever ended this one.
//!
//! The capture says "everything up to then is in the events I gave you". That
//! holds for the disk once all of those events are there, synced. The file is
//! written every ten seconds with what holds by then, and it is true for ever:
//! an old one, or none, only makes gaps wider.

use super::{Shared, Shelf, Store, disk, lock};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashMap, VecDeque},
    io,
    path::{Path, PathBuf},
};
use yebisu_recall::model::{Moment, TerminalUid};

/// The file's name in the recorder's folder.
pub(super) const NAME: &str = "heard";
/// How often the file is written.
const EVERY: u64 = 10_000;
/// Far more than any host has terminals.
const MAX_FILE: u64 = 16 << 20;
/// Words on a terminal that wait for the disk. There is one in a second, and what
/// waits is on the disk within twenty.
const MAX_OPEN: usize = 256;
/// Without any word on a terminal: what is read may have been printed so much
/// earlier, and so may what came next and was lost.
const LATE: u64 = 1_000;

/// Everything the terminal showed before `until` is recorded, or declared as
/// missing, in a recording of at least `seq` entries. One that has fewer has lost
/// some, and then this does not hold.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Claim {
    pub until: Moment,
    pub seq: u64,
}

/// What a tape knows of it.
#[derive(Default)]
pub(super) struct Claims {
    /// This holds whatever happens.
    sure: Claim,
    /// What will hold, and the moment of the last event before each. An event of
    /// the same moment may have come later, so nothing holds before that is safe
    /// as well.
    open: VecDeque<(Moment, Moment)>,
}

impl Claims {
    /// What an earlier run left, for a recording of `seq` entries.
    pub fn recall(&mut self, claim: Option<Claim>, seq: u64) {
        self.sure = claim.filter(|claim| claim.seq <= seq).unwrap_or_default();
    }

    /// Everything up to `until` was given. `last`: the moment of the last event.
    pub fn add(&mut self, until: Moment, last: Moment) {
        // With no event in between the later word says it all.
        if self.open.back().is_some_and(|(_, before)| *before == last) || self.is_full() {
            self.open.pop_back();
        }
        self.open.push_back((until, last));
    }

    fn is_full(&self) -> bool {
        self.open.len() >= MAX_OPEN
    }

    /// Events were lost that came before some of it.
    pub fn void(&mut self) {
        self.open.clear();
    }

    /// Every event before `lost` is safe, or every one there is. The recording
    /// has `seq` safe entries.
    pub fn settle(&mut self, lost: Option<Moment>, seq: u64) {
        while let Some((until, _)) = self
            .open
            .pop_front_if(|(_, last)| lost.is_none_or(|lost| *last < lost))
        {
            let until = self.sure.until.max(until);
            self.sure = Claim { until, seq };
        }
    }

    pub fn sure(&self) -> Claim {
        self.sure
    }

    /// Where a gap has to begin, when the last event is from `last`: whatever was
    /// given by then is recorded.
    pub fn until(&self, last: Moment) -> Moment {
        let open = self.open.back().map(|(until, _)| *until);
        let until = open.unwrap_or_default().max(self.sure.until);
        if until == Moment(0) {
            Moment(last.0.saturating_sub(LATE))
        } else {
            until
        }
    }
}

/// The file's content.
#[derive(Default, Serialize, Deserialize)]
struct Written {
    version: u32,
    /// When it was written, by the clock on the wall and by the one that only runs
    /// forward.
    at: Moment,
    steady: Moment,
    heard: Vec<(TerminalUid, Moment, u64)>,
}

const VERSION: u32 = 1;

/// What the file says, and nothing when there is none that reads.
fn read(path: &Path) -> Written {
    let file = disk::read(path, MAX_FILE).ok().flatten();
    let written: Option<Written> = file.and_then(|bytes| serde_json::from_slice(&bytes).ok());
    written
        .filter(|written| written.version == VERSION)
        .unwrap_or_default()
}

/// The moments in the file, as they were written.
pub(super) fn moments(path: &Path) -> HashMap<TerminalUid, Moment> {
    let heard = read(path).heard.into_iter();
    heard.map(|(uid, until, _)| (uid, until)).collect()
}

/// The file, for the one process that writes it.
pub(super) struct Heard {
    path: PathBuf,
    /// As it is in the file, terminals of cores that are away included.
    claims: HashMap<TerminalUid, Claim>,
    /// When it was written, by the steady clock.
    written: Option<Moment>,
    /// The file says something else.
    stale: bool,
}

impl Heard {
    /// `now` and `steady`: the two clocks. If the one on the wall was set back since
    /// the file was written, what was printed after a proof can have an earlier
    /// date than the proof, so that goes back as far. One set forward changes
    /// nothing. After a start of the host the other clock begins anew; then a
    /// moment that has not come yet says nothing.
    pub fn open(path: PathBuf, now: Moment, steady: Moment) -> Self {
        let written = read(&path);
        let back = steady
            .since(written.steady)
            .saturating_sub(now.since(written.at));
        let claim = |(uid, until, seq): (TerminalUid, Moment, u64)| {
            let until = Moment(until.0.saturating_sub(back));
            (until <= now).then_some((uid, Claim { until, seq }))
        };
        Self {
            claims: written.heard.into_iter().filter_map(claim).collect(),
            path,
            written: None,
            stale: false,
        }
    }

    pub fn claims(&self) -> &HashMap<TerminalUid, Claim> {
        &self.claims
    }

    fn is_due(&self, now: Moment) -> bool {
        self.written.is_none_or(|at| now.since(at) >= EVERY)
    }

    fn write(&mut self, cx: &Shared) -> io::Result<()> {
        let mut heard: Vec<_> = self
            .claims
            .iter()
            .map(|(uid, claim)| (*uid, claim.until, claim.seq))
            .collect();
        heard.sort_unstable();
        let written = Written {
            version: VERSION,
            at: cx.now(),
            steady: cx.steady(),
            heard,
        };
        self.stale = true;
        disk::replace(&*cx.disk, &self.path, &serde_json::to_vec(&written)?)?;
        self.stale = false;
        Ok(())
    }

    fn remove(&mut self, cx: &Shared, uid: TerminalUid) -> io::Result<()> {
        self.stale |= self.claims.remove(&uid).is_some();
        if self.stale { self.write(cx) } else { Ok(()) }
    }
}

impl Shared {
    /// What an earlier run could still say of a terminal.
    pub(super) fn claim(&self, uid: TerminalUid) -> Option<Claim> {
        lock(&self.heard).claims().get(&uid).copied()
    }

    /// It was forgotten, or its recording says itself that nobody saw it. After an
    /// error the file still names it.
    pub(super) fn claims_nothing(&self, uid: TerminalUid) -> io::Result<()> {
        lock(&self.heard).remove(self, uid)
    }
}

impl Store {
    /// Writes down until when each terminal was heard, if it is time to. What is
    /// to be on the disk for that is synced.
    pub(super) fn keep_heard(&self, now: bool) {
        let steady = self.cx.steady();
        if !now && !lock(&self.cx.heard).is_due(steady) {
            return;
        }
        let tapes: Shelf = lock(&self.tapes).clone();
        let mut found = Vec::new();
        for (uid, tape) in tapes {
            let mut tape = lock(&tape);
            found.push((uid, (!tape.is_over()).then(|| tape.claim())));
        }
        let mut heard = lock(&self.cx.heard);
        // Whoever forgets one from here on takes it out afterwards.
        let forgotten = lock(&self.forgotten);
        let mut news = heard.stale;
        for (uid, claim) in found {
            let is_known = |claim: &Claim| claim.until > Moment(0) && !forgotten.contains(&uid);
            let claim = claim.filter(is_known);
            let before = match claim {
                Some(claim) => heard.claims.insert(uid, claim),
                None => heard.claims.remove(&uid),
            };
            news |= before != claim;
        }
        drop(forgotten);
        // One that fails is made up for by the next.
        if !news || heard.write(&self.cx).is_ok() {
            heard.written = Some(steady);
        }
    }
}

#[cfg(test)]
#[path = "heard_tests.rs"]
mod tests;
