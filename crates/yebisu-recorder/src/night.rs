//! What the store holds, as the report and a reader of one screen want it: any
//! stretch of any terminal, a few segments in memory at a time.

mod git;
mod records;
mod tape;
mod words;

use crate::{
    Error, Result,
    config::Config,
    core::discover,
    import::Roots,
    journal::{self, Fact},
    mask::Rules,
    store::{
        TextInfo,
        reader::{Reader, Recorded},
    },
};
use std::{
    collections::{BTreeMap, HashMap},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
};
use tape::{Sight, Tape};
use words::Words;
use yebisu_recall::{
    extract::Line,
    model::{Entry, Event, Gap, GapCause, Moment, Place, Record, TerminalUid},
    report::{self, FullReport, Known, Repositories, Source, Standing, session::Session},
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
/// Who asks for a time that ends so shortly before now asks for everything until now.
const JUST_NOW: u64 = 60_000;
/// A clock that was set back by more made times that are wrong.
const WRONG: u64 = 5_000;
const DAY: u64 = 24 * 60 * 60 * 1000;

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
    words: Words,
    /// Nobody waits for the answer any more.
    gone: Arc<AtomicBool>,
    tapes: HashMap<TerminalUid, Tape>,
    segments: Vec<(TerminalUid, u32, Arc<Segment>)>,
    sights: Vec<Sight>,
    /// `None` until somebody asks.
    later: Option<HashMap<TerminalUid, Vec<(Moment, Gap)>>>,
    /// What a report reads beside the recordings; `None` when the settings or the
    /// masks do not read, for then nobody knows what has to be left out.
    beside: Option<Beside>,
}

struct Beside {
    config: Config,
    rules: Rules,
    roots: Roots,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Stretch {
    index: u32,
    from: Moment,
    to: Moment,
}

impl Night {
    pub fn open(reader: Reader, now: Moment) -> Result<Self> {
        Self::open_until(reader, now, Arc::default())
    }

    /// The same for somebody who may not wait: once `gone` is set, what is being made
    /// ends soon, with an error.
    pub fn open_until(mut reader: Reader, now: Moment, gone: Arc<AtomicBool>) -> Result<Self> {
        let mut listed: HashMap<TerminalUid, Vec<Stretch>> = HashMap::new();
        for file in reader.listing()?.files() {
            if let FileName::Segment { uid, index } = file.name {
                let (from, to) = (file.from, file.to);
                let stretch = Stretch { index, from, to };
                listed.entry(uid).or_default().push(stretch);
            }
        }
        let (terminals, damaged) = reader.terminals()?;
        Ok(Self {
            words: Words::open(&reader, gone.clone())?,
            gone,
            host: host_name(),
            now,
            asked: (Moment(0), now),
            terminals: terminals.into_iter().map(|one| (one.uid, one)).collect(),
            damaged,
            heard: reader.heard(),
            listed,
            tapes: HashMap::new(),
            segments: Vec::new(),
            sights: Vec::new(),
            later: None,
            beside: None,
            reader,
        })
    }

    fn goes_on(&self) -> Result<()> {
        match self.gone.load(Ordering::Relaxed) {
            true => Err(Error::Unwanted),
            false => Ok(()),
        }
    }

    /// The report from `from` to `to`, and the terminals whose unfinished segment
    /// it points into: an iPad cannot open those places before it is closed.
    pub fn report(&mut self, from: Moment, to: Moment) -> Result<(FullReport, Vec<TerminalUid>)> {
        let to = match to.plus(JUST_NOW) >= self.now {
            true => to.max(self.newest()),
            false => to,
        };
        self.asked = (from, to);
        self.beside = self.read_beside().ok();
        let asked = self.terminals.values().filter(|one| self.is_asked(one));
        let asked: Vec<&Recorded> = asked.collect();
        self.words.read_ahead(&asked, &(from..=to), self.now);
        let report = report::full(self, from, to)?;
        self.goes_on()?;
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

    fn read_beside(&self) -> Result<Beside> {
        let root = self.reader.root();
        Ok(Beside {
            config: Config::load(root)?,
            rules: Rules::load(root.mask_key())?,
            roots: Roots::here(),
        })
    }

    /// The last moment that anything is recorded under. It is after now when the
    /// clock was ahead and has been set back.
    fn newest(&mut self) -> Moment {
        let open = self.terminals.values();
        let open = open.filter(|one| !(one.meta.ended || one.meta.lost));
        let open: Vec<TerminalUid> = open.map(|one| one.uid).collect();
        // One that has ended can be from a clock that was wrong by years.
        let ended = self.terminals.values().map(|one| one.meta.at);
        let ended = ended.filter(|at| at.since(self.now) <= DAY).max();
        // One that does not read says so in the report.
        let spans = open.into_iter().filter_map(|uid| self.span(uid).ok()?);
        let last = spans.map(|(_, last, _)| last).max();
        last.max(ended).unwrap_or_default()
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
        self.goes_on()?;
        let is_it = |one: &(TerminalUid, u32, Arc<Segment>)| (one.0, one.1) == (uid, index);
        if let Some(at) = self.segments.iter().position(is_it) {
            let found = self.segments.remove(at);
            let segment = found.2.clone();
            self.segments.push(found);
            return Ok(segment);
        }
        let recorded = self.terminals.get(&uid);
        let recorded = recorded.ok_or(Error::NoSuchTerminal)?;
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
        Ok(Gap::joined(gaps))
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
        let mut last = None;
        for stretch in self.stretches(uid, from, to)? {
            let segment = self.segment(uid, stretch.index)?;
            tape::entries(&segment, from, to, &mut |entry| {
                last = Some((entry.at, entry.seq));
                each(entry);
                // What happened in this time has later moments, and a question
                // about it finds nothing.
                if let Event::Clock(wall) = entry.event
                    && entry.at.since(wall) > WRONG
                {
                    let gap = Gap {
                        cause: GapCause::Unexplained,
                        from: wall,
                        to: entry.at,
                        lines: None,
                    };
                    each(&Entry {
                        event: Event::Gap(gap),
                        ..*entry
                    });
                }
            })?;
        }
        let open = self.open_gap(uid)?;
        if let Some((cause, since)) = open.filter(|(_, at)| *at <= to && self.now >= from) {
            let until = self.now.min(to).max(since);
            // It is in no recording, and whoever looks for evidence at its place has
            // to find the screen that stood there since.
            let last = match last {
                Some(last) => Some(last),
                None => self.last_before(uid, from)?,
            };
            let (at, seq) = last.unwrap_or((from, 0));
            each(&Entry {
                at,
                seq,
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

    /// The last entry of a terminal before a moment.
    fn last_before(&mut self, uid: TerminalUid, at: Moment) -> Result<Option<(Moment, u64)>> {
        let Some(before) = at.0.checked_sub(1).map(Moment) else {
            return Ok(None);
        };
        let Some(stretch) = self.stretches(uid, Moment(0), before)?.pop() else {
            return Ok(None);
        };
        let segment = self.segment(uid, stretch.index)?;
        let mut last = None;
        // Its first entries are as old as what they say again.
        tape::entries(&segment, stretch.from, before, &mut |entry| {
            last = Some((entry.at, entry.seq));
        })?;
        Ok(last)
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
        let is_looked_at = terminal.meta.aside.is_some();
        let heard = match self.heard.get(&uid) {
            Some(heard) => Some(*heard),
            // Nothing was proven so far; its last entry is all there is.
            None => self.span(uid)?.map(|(_, last, _)| last),
        };
        let cause = match self.reader.root().is_locked() {
            true if is_looked_at => GapCause::ScreensOnly,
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
        self.words.texts()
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
        let mut lines = Vec::new();
        self.each_line(uid, from, to, &mut |line| lines.push(line))?;
        Ok(lines)
    }

    fn each_line(
        &mut self,
        uid: TerminalUid,
        from: Moment,
        to: Moment,
        each: &mut dyn FnMut(Line),
    ) -> yebisu_recall::Result<()> {
        let recorded = self.terminals.get(&uid);
        self.words
            .each(&self.reader, recorded, uid, &(from..=to), self.now, each)
            .map_err(damage)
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

    fn sessions(&mut self, from: Moment, to: Moment) -> Vec<Session> {
        let Some(beside) = self.beside.as_ref().filter(|one| one.config.import) else {
            return Vec::new();
        };
        // Without the list nobody knows what was forgotten.
        let host = self.reader.root().host();
        let Ok(listing) = self.reader.listing() else {
            return Vec::new();
        };
        let wanted = records::Wanted {
            host,
            roots: &beside.roots,
            exclude: &beside.config.exclude,
            mask: &beside.rules,
            is_forgotten: &|uid| listing.is_forgotten(uid),
            times: (from, to),
            gone: &self.gone,
        };
        records::sessions(&wanted).map_or_else(|_| Vec::new(), |(sessions, _)| sessions)
    }

    fn repositories(&mut self, folders: &[String], from: Moment, to: Moment) -> Repositories {
        let Some(beside) = &self.beside else {
            return Repositories::default();
        };
        git::repositories(
            folders,
            &git::Wanted {
                exclude: &beside.config.exclude,
                mask: &|text| beside.rules.mask_text(text),
                times: (from, to),
                gone: &self.gone,
            },
        )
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
fn damage(error: Error) -> yebisu_recall::Error {
    match error {
        Error::Recall(error) => error,
        Error::Io { source, .. } => source.into(),
        _ => yebisu_recall::Error::Invalid("recording"),
    }
}

#[cfg(test)]
#[path = "night/night_tests.rs"]
mod tests;
