//! What the store holds, as the report and a reader of one screen want it: any
//! stretch of any terminal, a few segments in memory at a time.

mod tape;

use crate::{
    Result,
    core::discover,
    journal::{self, Fact},
    store::{
        TextInfo,
        reader::{Reader, Recorded},
    },
    text::Rest,
};
use std::{
    collections::{BTreeMap, HashMap},
    ops::ControlFlow,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};
use tape::{Sight, Tape};
use yebisu_recall::{
    extract::Line,
    index::Cache,
    model::{Entry, Event, Gap, GapCause, Moment, Place, Record, TerminalUid},
    report::{self, Known, Report, Source, Standing},
    segment::Segment,
    sync::FileName,
};

/// Unpacked segments in memory; one is at most 64 MiB, and mostly far less.
const SEGMENTS: usize = 4;
/// Players that stay where they are: the evidence of a row is often close
/// together.
const SIGHTS: usize = 2;
/// A terminal that was heard so lately goes on being recorded. What the masks and
/// the disk hold back, and one that is only looked at now and then, take a minute.
const LATELY: u64 = 120_000;
/// Threads that read text.
const THREADS: usize = 4;
/// Unsealed blocks of index files.
const CACHE: usize = 16 << 20;

/// The recordings of this host as they were when it was opened.
pub struct Night {
    reader: Reader,
    host: String,
    now: Moment,
    /// The time that the report is about.
    asked: (Moment, Moment),
    terminals: BTreeMap<TerminalUid, Recorded>,
    /// Those whose key or record does not read.
    damaged: Vec<TerminalUid>,
    /// [`Reader::heard`].
    heard: HashMap<TerminalUid, Moment>,
    /// Segments by terminal, with their first and last moment.
    listed: HashMap<TerminalUid, Vec<Stretch>>,
    texts: Vec<TextInfo>,
    cache: Arc<Cache>,
    tapes: HashMap<TerminalUid, Tape>,
    segments: Vec<(TerminalUid, u32, Arc<Segment>)>,
    sights: Vec<Sight>,
    /// Text of terminals that is in no index file yet.
    rests: HashMap<TerminalUid, Vec<Line>>,
    /// `None` until somebody asks.
    later: Option<HashMap<TerminalUid, Vec<(Moment, Gap)>>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    index: u32,
    from: Moment,
    to: Moment,
}

impl Night {
    pub fn open(mut reader: Reader, now: Moment) -> Result<Self> {
        let mut listed: HashMap<TerminalUid, Vec<Stretch>> = HashMap::new();
        for file in reader.listing()?.files() {
            if let FileName::Segment { uid, index } = file.name {
                let (from, to) = (file.from, file.to);
                let stretch = Stretch { index, from, to };
                listed.entry(uid).or_default().push(stretch);
            }
        }
        let (terminals, damaged) = reader.terminals()?;
        let texts = reader.texts()?;
        Ok(Self {
            host: host_name(),
            now,
            asked: (Moment(0), now),
            terminals: terminals.into_iter().map(|one| (one.uid, one)).collect(),
            damaged,
            heard: reader.heard(),
            listed,
            texts,
            cache: Cache::new(CACHE),
            tapes: HashMap::new(),
            segments: Vec::new(),
            sights: Vec::new(),
            rests: HashMap::new(),
            later: None,
            reader,
        })
    }

    /// The report from `from` to `to`, and the terminals whose unfinished segment
    /// it points into: an iPad cannot open those places before it is closed.
    pub fn report(&mut self, from: Moment, to: Moment) -> Result<(Report, Vec<TerminalUid>)> {
        self.asked = (from, to);
        self.read_rests();
        let report = report::night(self, from, to)?;
        let facts = report.rows.iter().flat_map(|row| &row.facts);
        let mut uids: Vec<TerminalUid> = facts
            .map(|statement| statement.evidence.place)
            .filter(|place| {
                let tape = self.tapes.get(&place.uid);
                tape.is_some_and(|tape| tape.is_unfinished_at(place.at))
            })
            .map(|place| place.uid)
            .collect();
        uids.sort_unstable();
        uids.dedup();
        Ok((report, uids))
    }

    /// The rows of the screen at a place; without a number, after everything of
    /// that moment. The nearest screen is no answer: `None` then.
    pub fn screen_at(
        &mut self,
        uid: TerminalUid,
        at: Moment,
        seq: Option<u64>,
    ) -> Result<Option<Vec<String>>> {
        let found = self.tape(uid)?.map(|tape| tape.find(at, seq));
        for index in found.unwrap_or_default() {
            if let Some(sight) = self.sights.iter().position(|one| one.is_of(uid, index)) {
                let sight = self.sights.remove(sight);
                self.sights.push(sight);
            } else {
                let segment = self.segment(uid, index)?;
                if self.sights.len() >= SIGHTS {
                    self.sights.remove(0);
                }
                self.sights.push(Sight::new(uid, index, segment)?);
            }
            let rows = self.sights.last_mut().and_then(|sight| sight.rows(at, seq));
            if rows.is_some() {
                return Ok(rows);
            }
        }
        Ok(None)
    }

    fn tape(&mut self, uid: TerminalUid) -> Result<Option<&Tape>> {
        if self.damaged.contains(&uid) {
            return Err(yebisu_recall::Error::Invalid("terminal's record").into());
        }
        if !self.tapes.contains_key(&uid) {
            let Some(recorded) = self.terminals.get(&uid) else {
                return Ok(None);
            };
            let listed = self.listed.get(&uid).map_or(&[][..], Vec::as_slice);
            self.tapes.insert(uid, Tape::read(recorded, listed)?);
        }
        Ok(self.tapes.get(&uid))
    }

    fn segment(&mut self, uid: TerminalUid, index: u32) -> Result<Arc<Segment>> {
        let is_it = |one: &(TerminalUid, u32, Arc<Segment>)| (one.0, one.1) == (uid, index);
        if let Some(at) = self.segments.iter().position(is_it) {
            let found = self.segments.remove(at);
            let segment = found.2.clone();
            self.segments.push(found);
            return Ok(segment);
        }
        let recorded = self.terminals.get(&uid);
        let recorded = recorded.ok_or(crate::Error::NoSuchTerminal)?;
        let segment = match self.tapes.get(&uid).and_then(|tape| tape.unfinished(index)) {
            Some(plain) => Segment::decode(plain)?,
            None => recorded.decoded(index)?,
        };
        if self.segments.len() >= SEGMENTS {
            self.segments.remove(0);
        }
        let segment = Arc::new(segment);
        self.segments.push((uid, index, segment.clone()));
        Ok(segment)
    }

    /// The stretches of a terminal that touch a time, in order.
    fn stretches(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Stretch>> {
        let tape = self.tape(uid)?;
        let all = tape.map(Tape::stretches).unwrap_or_default().iter();
        Ok(all
            .filter(|one| one.from <= to && one.to >= from)
            .copied()
            .collect())
    }

    /// The gaps of a terminal that reach into a time. One is written when it is
    /// over, and some only when the terminal ends: those that came later are in
    /// the journal, so that nobody has to read a month to know a day.
    pub fn gaps(&mut self, uid: TerminalUid, from: Moment, to: Moment) -> Result<Vec<Gap>> {
        let mut gaps = Vec::new();
        self.each(uid, from, to, &mut |entry| {
            if let Event::Gap(gap) = entry.event
                && gap.from <= to
                && gap.to >= from
            {
                gaps.push(gap);
            }
        })?;
        let later = self.later()?.get(&uid).into_iter().flatten();
        let later = later.filter(|(at, gap)| *at > to && gap.from <= to && gap.to >= from);
        for (_, gap) in later {
            if !gaps.contains(gap) {
                gaps.push(*gap);
            }
        }
        Ok(gaps)
    }

    /// Gaps by the journal, and when each was written.
    fn later(&mut self) -> Result<&HashMap<TerminalUid, Vec<(Moment, Gap)>>> {
        if self.later.is_none() {
            let mut later: HashMap<TerminalUid, Vec<(Moment, Gap)>> = HashMap::new();
            let mut paused = HashMap::new();
            for line in self.reader.journal()? {
                let (uid, gap) = match line.fact {
                    Fact::Loss { uid, gap } => (uid, gap),
                    Fact::Paused { uid } => {
                        paused.entry(uid).or_insert(line.at);
                        continue;
                    }
                    Fact::Resumed { uid } => {
                        let Some(from) = paused.remove(&uid) else {
                            continue;
                        };
                        let (cause, to, lines) = (GapCause::Paused, line.at, None);
                        let gap = Gap {
                            cause,
                            from,
                            to,
                            lines,
                        };
                        (uid, gap)
                    }
                    _ => continue,
                };
                later.entry(uid).or_default().push((line.at, gap));
            }
            self.later = Some(later);
        }
        Ok(self.later.get_or_insert_default())
    }

    fn each(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> Result<()> {
        let mut last = 0;
        for stretch in self.stretches(uid, from, to)? {
            let segment = self.segment(uid, stretch.index)?;
            tape::entries(&segment, from, to, each)?;
            last = segment.head().last.seq;
        }
        let open = self.open_gap(uid)?;
        if let Some((cause, since)) = open.filter(|(_, at)| *at <= to && self.now >= from) {
            let until = self.now.min(to).max(since);
            each(&Entry {
                at: until,
                seq: last,
                event: Event::Gap(Gap {
                    cause,
                    from: since,
                    to: until,
                    lines: None,
                }),
            });
        }
        Ok(())
    }

    /// Why nothing is known of a terminal now, and since when: a gap is written
    /// only when it is over.
    fn open_gap(&mut self, uid: TerminalUid) -> Result<Option<(GapCause, Moment)>> {
        let Some(terminal) = self.terminals.get(&uid) else {
            return Ok(None);
        };
        if let Some(since) = terminal.meta.paused {
            return Ok(Some((GapCause::Paused, since)));
        }
        if terminal.meta.ended || terminal.meta.lost {
            return Ok(None);
        }
        let heard = match self.heard.get(&uid) {
            Some(heard) => Some(*heard),
            // Nothing was proven so far; its last entry is all there is.
            None => self.span(uid)?.map(|(_, last, _)| last),
        };
        let cause = match self.reader.root().is_locked() {
            // Its core is away, or of a version that lets nothing be proven.
            true => GapCause::Unexplained,
            false => GapCause::RecorderDown,
        };
        let is_old = |heard: &Moment| self.now.since(*heard) >= LATELY;
        Ok(heard.filter(is_old).map(|heard| (cause, heard)))
    }

    /// The first and the last recorded moment of a terminal, and how many segments
    /// it has.
    pub fn span(&mut self, uid: TerminalUid) -> Result<Option<(Moment, Moment, usize)>> {
        let tape = self.tape(uid)?;
        Ok(tape.and_then(Tape::span))
    }

    pub fn recorded(&self) -> impl Iterator<Item = &Recorded> {
        self.terminals.values()
    }

    pub fn texts(&self) -> &[TextInfo] {
        &self.texts
    }

    /// The text of a terminal that is in no file, made once.
    fn rest(&mut self, uid: TerminalUid) -> Result<&[Line]> {
        if !self.rests.contains_key(&uid) {
            let lines = match self.terminals.get(&uid) {
                Some(recorded) => self.rest_of(recorded)?,
                None => Vec::new(),
            };
            self.rests.insert(uid, lines);
        }
        Ok(self.rests.get(&uid).map_or(&[], Vec::as_slice))
    }

    fn rest_of(&self, recorded: &Recorded) -> Result<Vec<Line>> {
        let covers = self.texts.iter().flat_map(|info| &info.covers);
        let covers = covers.filter(|cover| cover.uid == recorded.uid);
        let covered = covers.filter_map(|cover| Some((cover.segments?.1, cover.until)));
        let covered = covered.max_by_key(|(index, _)| *index);
        let mut lines = Vec::new();
        Rest::new(recorded, covered).lines(self.now, &mut |line| lines.push(line))?;
        Ok(lines)
    }

    /// The same for all terminals that the report will ask about: of what the
    /// report reads it takes the most time, and several can be read at once.
    fn read_rests(&mut self) {
        let wanted: Vec<&Recorded> = self
            .terminals
            .values()
            .filter(|one| self.is_asked(one) && !self.rests.contains_key(&one.uid))
            .collect();
        let next = AtomicUsize::new(0);
        let found = Mutex::new(HashMap::new());
        let work = || {
            while let Some(one) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                // One that does not read is asked again, and says so then.
                if let Ok(lines) = self.rest_of(one) {
                    let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                    found.insert(one.uid, lines);
                }
            }
        };
        thread::scope(|scope| {
            for _ in 1..THREADS.min(wanted.len()) {
                scope.spawn(work);
            }
            work();
        });
        self.rests
            .extend(found.into_inner().unwrap_or_else(PoisonError::into_inner));
    }

    /// Whether a terminal existed in the time that the report is about.
    fn is_asked(&self, one: &Recorded) -> bool {
        let (from, to) = self.asked;
        let is_over = one.meta.ended || one.meta.lost;
        one.meta.first <= to && !(is_over && one.meta.at < from)
    }
}

/// The name this host has for people.
pub fn host_name() -> String {
    let name = rustix::system::uname();
    name.nodename().to_string_lossy().into_owned()
}

impl Source for Night {
    fn terminals(&mut self) -> Vec<Known> {
        let there = self.terminals.values().filter(|one| self.is_asked(one));
        let there = there.map(|one| (one.uid, one.meta.record.clone()));
        // Nobody knows when these ran, so they are part of any night.
        let damaged = self.damaged.iter().map(|uid| {
            let address = uid.to_string().chars().take(8).collect();
            let record = Record {
                address,
                ..Record::default()
            };
            (*uid, record)
        });
        let known = there.chain(damaged).map(|(uid, record)| Known {
            uid,
            record,
            host: self.host.clone(),
        });
        known.collect()
    }

    fn entries(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(&Entry),
    ) -> yebisu_recall::Result<()> {
        self.each(uid, from, to, each).map_err(damage)
    }

    fn lines(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
    ) -> yebisu_recall::Result<Vec<Line>> {
        let mut found = Vec::new();
        let mut files: Vec<(u32, u64)> = Vec::new();
        for info in &self.texts {
            let own = info.covers.iter().find(|cover| cover.uid == uid);
            let first = own.and_then(|cover| cover.segments).map(|(first, _)| first);
            if info.from <= to && info.to >= from {
                files.extend(first.map(|first| (first, info.id)));
            }
        }
        files.sort_unstable();
        for (_, id) in files {
            let file = self.reader.text(id).map_err(damage)?;
            let (_, index) = file.index(&self.cache).map_err(damage)?;
            index.lines(uid, from, to, |line| {
                found.push(line);
                ControlFlow::Continue(())
            })?;
        }
        let rest = self.rest(uid).map_err(damage)?.iter();
        let is_wanted = |line: &&Line| line.place.at >= from && line.place.at <= to;
        found.extend(rest.filter(is_wanted).cloned());
        Ok(found)
    }

    fn screen(&mut self, place: Place) -> Option<Vec<String>> {
        self.screen_at(place.uid, place.at, Some(place.seq)).ok()?
    }

    fn unrecorded(&mut self, from: Moment, to: Moment) -> Vec<Gap> {
        let Ok(journal) = self.reader.journal() else {
            // Nobody knows when it ran.
            return vec![unrecorded(GapCause::RecorderDown, from, to, false)];
        };
        let booted = discover::booted();
        let mut gaps: Vec<Gap> = journal::outages(&journal)
            .into_iter()
            .map(|outage| {
                let was_off = booted.is_some_and(|at| outage.from < at && at <= outage.to);
                let cause = match outage.slept || was_off {
                    true => GapCause::HostDown,
                    false => GapCause::RecorderDown,
                };
                unrecorded(cause, outage.from, outage.to, outage.slept)
            })
            .collect();
        if !self.reader.root().is_locked() {
            // No recorder runs now, and nobody has said so yet.
            let since = journal::whole_until(&journal);
            gaps.push(unrecorded(GapCause::RecorderDown, since, self.now, false));
        }
        gaps.retain(|gap| gap.from <= to && gap.to >= from);
        gaps
    }

    fn standing(&mut self, known: &Known, at: Moment) -> yebisu_recall::Result<Standing> {
        let Some(before) = at.0.checked_sub(1).map(Moment) else {
            return Ok(Standing::default());
        };
        let stretches = self
            .stretches(known.uid, Moment(0), before)
            .map_err(damage)?;
        let mut standing = tape::Stood::default();
        for stretch in stretches.iter().rev().take(tape::LOOK_BACK) {
            let segment = self.segment(known.uid, stretch.index).map_err(damage)?;
            if !standing.go_back(known.uid, &segment, before)? {
                break;
            }
        }
        Ok(standing.over())
    }
}

fn unrecorded(cause: GapCause, from: Moment, to: Moment, slept: bool) -> Gap {
    Gap {
        cause,
        from,
        to,
        lines: slept.then_some(0),
    }
}

/// The report only wants to know that something does not read.
fn damage(error: crate::Error) -> yebisu_recall::Error {
    match error {
        crate::Error::Recall(error) => error,
        crate::Error::Io { source, .. } => source.into(),
        _ => yebisu_recall::Error::Invalid("recording"),
    }
}

#[cfg(test)]
#[path = "night/night_tests.rs"]
mod tests;
