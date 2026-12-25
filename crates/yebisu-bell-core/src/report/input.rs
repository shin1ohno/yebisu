//! One host's record on its way into the comparison. Every line is checked
//! for size, shape and place here, and every text in it is made safe to print,
//! so nothing behind this file handles raw input. What is missing or damaged
//! is kept as [`Damage`]; it is never skipped in silence.

use super::line::{clean, plausible, printable};
use crate::{
    id::{Epoch, HostId},
    record::{Event, Line},
};
use std::collections::HashSet;

/// The longest line read. The program never writes a longer one.
pub const MAX_LINE: usize = 16 * 1024;
/// Lines kept of one record, the newest ones: many weeks of a busy host.
pub const MAX_LINES: usize = 500_000;
/// Lines dropped at once when a record is longer, so that it stays fast.
const DROPPED: usize = MAX_LINES / 8;
/// Pairings kept of the dropped lines; without them nobody knows which device
/// was a phone.
const MAX_PAIRINGS: usize = 1_000;
/// Different kinds of damage kept one by one; the amounts of all are kept.
const MAX_DAMAGE: usize = 1_000;
/// A numbering may start over with a new file, but not in the past.
const BACK_MS: u64 = 3_600_000;

/// The `source` of a question the owner made with `yebisu-bell ask-test`.
pub const TEST_SOURCE: &str = "ask_test";
/// The `source` of a `gap` that is about the record: lines could not be written.
pub const RECORD_GAP: &str = "record";
/// The `source` of a `gap` that is about every source: all of them are gone, and
/// the program withdrew every question.
pub const SOURCES_GAP: &str = "sources";
/// Apple's place in the line of a push that was left out on purpose: the question
/// follows another one of the same agent that only the terminal can answer now.
pub const REPLACES: &str = "replaces";
/// The build part of a version, as in `0.1.1+trial`, of a run under the test runner.
pub const TRIAL_BUILD: &str = "trial";

/// Which host wrote a record. Pushes, receipts and pairings are the hub's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    Hub,
    Satellite,
}

/// What is wrong with a record at one place.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Damage {
    /// Too long, not a line of this version, or with an impossible time.
    Unreadable,
    /// Cut off by a crash. The next line has its number, so what it described
    /// never happened.
    Torn,
    /// The program itself noted that it could not write some lines.
    Unwritten,
    /// The numbering jumps: this many lines are gone.
    Missing,
    /// The first line given is not the first line written.
    BeginsLate,
    /// The same line again; it was used once.
    Repeated,
    /// The numbering goes back without starting over.
    Disorder,
    /// The oldest lines beyond [`MAX_LINES`]; dropped.
    TooMany,
}

impl Damage {
    /// Whether lines the comparison needs may be gone.
    const fn loses(self) -> bool {
        !matches!(self, Self::Repeated | Self::Torn)
    }
}

#[derive(Clone, Copy, Debug)]
pub(super) struct Hurt {
    pub damage: Damage,
    /// The last good `seq` before it.
    pub after_seq: Option<u64>,
    pub amount: u64,
    /// The index the next good line gets.
    pub position: usize,
}

/// The lines of one host, in the order of the file.
#[derive(Clone, Debug)]
pub struct Record {
    pub(super) role: Role,
    pub(super) name: String,
    pub(super) lines: Vec<Line>,
    pub(super) hurts: Vec<Hurt>,
    /// How often the numbering started over; what was lost right before that
    /// cannot be seen.
    pub(super) restarts_of_count: u32,
    /// Unreadable lines since the last good one: they explain a jump.
    unread: u64,
    /// Of these, lines that just end too early, as a crash leaves them.
    cut_off: u64,
    /// Where the current numbering starts in `lines`.
    numbering: usize,
}

impl Record {
    /// `name` is how the report calls the host.
    pub fn new(role: Role, name: &str) -> Self {
        Self {
            role,
            name: clean(name),
            lines: Vec::new(),
            hurts: Vec::new(),
            restarts_of_count: 0,
            unread: 0,
            cut_off: 0,
            numbering: 0,
        }
    }

    /// A record from lines that were read elsewhere.
    pub fn from_lines(role: Role, name: &str, lines: impl IntoIterator<Item = Line>) -> Self {
        let mut record = Self::new(role, name);
        for line in lines {
            record.push(line);
        }
        record
    }

    /// Reads the bytes of one record file. Call it once per file, oldest first.
    pub fn read(&mut self, file: &[u8]) {
        let mut lines = file.split(|byte| *byte == b'\n').peekable();
        while let Some(line) = lines.next() {
            if lines.peek().is_some() {
                self.read_line(line);
            } else {
                self.read_end(line);
            }
        }
    }

    /// After the last line feed there is nothing, or a line that a crash cut
    /// off or that is being written now.
    fn read_end(&mut self, end: &[u8]) {
        let end = end.trim_ascii();
        if end.is_empty() {
            return;
        }
        match parse(end) {
            Ok(line) => self.push(line),
            Err(Unread::CutOff) => self.torn(),
            Err(Unread::Damaged) => self.unreadable(),
        }
    }

    /// Reads one line of a file; an empty one means nothing.
    pub fn read_line(&mut self, line: &[u8]) {
        let line = line.trim_ascii();
        if line.is_empty() {
            return;
        }
        match parse(line) {
            Ok(line) => self.push(line),
            Err(why) => {
                self.unreadable();
                self.cut_off = self
                    .cut_off
                    .saturating_add(u64::from(why == Unread::CutOff));
            }
        }
    }

    /// Notes a line that the caller could not read.
    pub fn unreadable(&mut self) {
        self.unread = self.unread.saturating_add(1);
        self.hurt(Damage::Unreadable, 1);
    }

    /// Notes that a file ended inside a line.
    pub fn torn(&mut self) {
        self.hurt(Damage::Torn, 1);
    }

    pub fn push(&mut self, line: Line) {
        if !plausible(&line) {
            return self.unreadable();
        }
        if self.lines.len() >= MAX_LINES {
            self.drop_oldest();
        }
        let last = self.lines.last().map(|last| (last.seq, last.at_ms));
        match last {
            None => {
                let missing = line.seq.saturating_sub(1).saturating_sub(self.unread);
                if missing > 0 {
                    self.hurt(Damage::BeginsLate, missing);
                }
            }
            Some((last, _)) if line.seq > last => {
                let gone = line.seq - last - 1;
                // An unreadable line holds a number too: it is not also missing.
                // One whose number was given again was torn, if it looks so. Any
                // other was written and synced, and what it said has happened.
                self.were_torn(self.unread.saturating_sub(gone).min(self.cut_off));
                let missing = gone.saturating_sub(self.unread);
                if missing > 0 {
                    self.hurt(Damage::Missing, missing);
                }
            }
            Some((_, at_ms)) => {
                if self.holds(&line) {
                    return self.hurt(Damage::Repeated, 1);
                }
                if line.seq <= 1 && line.at_ms.saturating_add(BACK_MS) >= at_ms {
                    self.restarts_of_count = self.restarts_of_count.saturating_add(1);
                } else {
                    self.hurt(Damage::Disorder, 1);
                }
                self.numbering = self.lines.len();
            }
        }
        (self.unread, self.cut_off) = (0, 0);
        let line = printable(line);
        // After a torn line the program writes this too; that is known already.
        if matches!(&line.event, Event::Gap { source } if source == RECORD_GAP) && !self.torn_here()
        {
            self.hurt(Damage::Unwritten, 1);
        }
        self.lines.push(line);
    }

    fn torn_here(&self) -> bool {
        let here = self.lines.len();
        self.hurts
            .iter()
            .rev()
            .take_while(|hurt| hurt.position == here)
            .any(|hurt| hurt.damage == Damage::Torn)
    }

    /// Turns `amount` of the unreadable lines right before this place into torn ones.
    fn were_torn(&mut self, amount: u64) {
        if amount == 0 {
            return;
        }
        let here = self.lines.len();
        self.hurts.retain_mut(|hurt| {
            if hurt.position == here && hurt.damage == Damage::Unreadable {
                hurt.amount = hurt.amount.saturating_sub(amount);
            }
            hurt.amount > 0
        });
        self.hurt(Damage::Torn, amount);
    }

    /// Makes room for newer lines. Who judges a long record asks for its last
    /// weeks, so the oldest lines go, except for pairings.
    fn drop_oldest(&mut self) {
        let pairing = |line: &Line| {
            matches!(
                line.event,
                Event::DevicePaired { .. } | Event::DeviceRevoked { .. }
            )
        };
        let mut kept: Vec<Line> = self.lines[..DROPPED]
            .iter()
            .filter(|line| pairing(line))
            .cloned()
            .collect();
        kept.drain(..kept.len().saturating_sub(MAX_PAIRINGS));
        let (kept_lines, dropped) = (kept.len(), DROPPED - kept.len());
        self.lines.splice(..DROPPED, kept);
        // What lay among the dropped lines now lies before all that are left.
        let moved = |position: usize| position.checked_sub(DROPPED).map(|at| at + kept_lines);
        self.numbering = moved(self.numbering).unwrap_or(0);
        for hurt in &mut self.hurts {
            hurt.position = moved(hurt.position).unwrap_or(0);
        }
        let amount = u64::try_from(dropped).unwrap_or(u64::MAX);
        let earlier = self.hurts.first_mut();
        if let Some(earlier) = earlier.filter(|hurt| hurt.damage == Damage::TooMany) {
            earlier.amount = earlier.amount.saturating_add(amount);
        } else {
            let hurt = Hurt {
                damage: Damage::TooMany,
                after_seq: None,
                amount,
                position: 0,
            };
            self.hurts.insert(0, hurt);
        }
    }

    /// Whether the current numbering has exactly this line already.
    fn holds(&self, line: &Line) -> bool {
        let current = &self.lines[self.numbering..];
        current
            .binary_search_by_key(&line.seq, |held| held.seq)
            .is_ok_and(|index| current[index] == printable(line.clone()))
    }

    fn hurt(&mut self, damage: Damage, amount: u64) {
        let position = self.lines.len();
        let full = self.hurts.len() >= MAX_DAMAGE;
        // Damage of one kind at one place is one entry; when the list is full,
        // the amount still counts with the last entry of its kind.
        let joined = self
            .hurts
            .iter_mut()
            .rev()
            .take(if full { MAX_DAMAGE } else { 4 })
            .find(|held| held.damage == damage && (full || held.position == position));
        if let Some(held) = joined {
            held.amount = held.amount.saturating_add(amount);
        } else {
            self.hurts.push(Hurt {
                damage,
                after_seq: self.lines.last().map(|line| line.seq),
                amount,
                position,
            });
        }
    }

    /// The host that wrote this record: it says so at every start. A record
    /// whose starts are lost is known by the questions of its own.
    pub(super) fn host(&self) -> Option<HostId> {
        let started = self.lines.iter().find_map(|line| match &line.event {
            Event::Start { host, .. } => Some(*host),
            _ => None,
        });
        started.or_else(|| {
            let mut waits = self.lines.iter().filter_map(|line| match &line.event {
                Event::Wait { host, .. } => Some(*host),
                _ => None,
            });
            let first = waits.next()?;
            waits.all(|host| host == first).then_some(first)
        })
    }

    /// Runs under the test runner. They are not the owner's use.
    pub(super) fn trials(&self) -> HashSet<Epoch> {
        self.lines
            .iter()
            .filter(|line| match &line.event {
                Event::Start { version, .. } => version
                    .split_once('+')
                    .is_some_and(|(_, build)| build.split('.').any(|part| part == TRIAL_BUILD)),
                _ => false,
            })
            .map(|line| line.epoch)
            .collect()
    }

    /// Whether a line the audit needs may be gone before `position`.
    pub(super) fn whole_before(&self, position: usize) -> bool {
        !self
            .hurts
            .iter()
            .any(|hurt| hurt.damage.loses() && hurt.position <= position)
    }

    /// Where the first line that may have mattered is gone.
    pub(super) fn first_loss(&self) -> Option<usize> {
        let mut losses = self.hurts.iter().filter(|hurt| hurt.damage.loses());
        losses.next().map(|hurt| hurt.position)
    }

    pub(super) fn whole(&self) -> bool {
        self.whole_before(usize::MAX)
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Unread {
    /// It ends too early and is right up to there.
    CutOff,
    Damaged,
}

/// Parses one line, after its size was checked.
fn parse(line: &[u8]) -> Result<Line, Unread> {
    if line.len() > MAX_LINE {
        return Err(Unread::Damaged);
    }
    serde_json::from_slice(line).map_err(|error| {
        // A damaged quotation mark also makes the parser run to the end, but
        // then the brace that closes every line is still there.
        if error.is_eof() && line.last() != Some(&b'}') {
            Unread::CutOff
        } else {
            Unread::Damaged
        }
    })
}
