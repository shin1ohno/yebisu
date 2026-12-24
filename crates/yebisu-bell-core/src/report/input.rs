//! One host's record on its way into the comparison. Every line is checked
//! for size, shape and place here, and every text in it is made safe to print,
//! so nothing behind this file handles raw input. What is missing or damaged
//! is kept as [`Damage`]; it is never skipped in silence.

use crate::{
    id::{Epoch, HostId, QuestionId},
    record::{Event, Line},
    text,
};
use std::collections::HashSet;

/// The longest line read. The program never writes a longer one.
pub const MAX_LINE: usize = 16 * 1024;
/// Lines read from one record: a busy host writes a few thousand a week.
pub const MAX_LINES: usize = 500_000;
/// Times beyond this cannot be dates in JavaScript, so the line is damaged.
const MAX_TIME: u64 = 8_640_000_000_000_000;
/// Different kinds of damage kept one by one; the amounts of all are kept.
const MAX_DAMAGE: usize = 1_000;
const MAX_NAME: usize = 64;
const MAX_WORD: usize = 32;
/// A numbering may start over with a new file, but not in the past.
const BACK_MS: u64 = 3_600_000;
/// The source of a `gap` that is about the record itself.
const OWN_GAP: &str = "record";

/// The `source` of a question the owner made with `yebisu-bell ask-test`.
pub const TEST_SOURCE: &str = "ask_test";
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
    /// Beyond [`MAX_LINES`]; not read.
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
        let mut lines = file.split(|byte| *byte == b'\n');
        // After the last line feed there is nothing, or a line that a crash
        // cut off or that is being written now.
        let tail = lines.next_back().unwrap_or_default();
        lines.for_each(|line| self.read_line(line));
        match serde_json::from_slice(tail) {
            Ok(line) if tail.len() <= MAX_LINE => self.push(line),
            _ if tail.trim_ascii().is_empty() => {}
            _ => self.torn(),
        }
    }

    /// Reads one line of a file; an empty one means nothing.
    pub fn read_line(&mut self, line: &[u8]) {
        let line = line.trim_ascii();
        if line.is_empty() {
            return;
        }
        if line.len() > MAX_LINE {
            return self.unreadable();
        }
        match serde_json::from_slice(line) {
            Ok(line) => self.push(line),
            Err(_) => self.unreadable(),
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
            return self.hurt(Damage::TooMany, 1);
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
                // One whose number was given again was torn.
                self.were_torn(self.unread.saturating_sub(gone));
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
        self.unread = 0;
        let line = printable(line);
        // After a torn line the program writes this too; that is known already.
        if matches!(&line.event, Event::Gap { source } if source == OWN_GAP) && !self.torn_here() {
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

/// Whether a question was made to try the way, not by an agent.
pub(super) fn is_test(agent: &str, source: &str) -> bool {
    source == TEST_SOURCE || word(agent) == TEST_SOURCE
}

pub(super) fn question_of(event: &Event) -> Option<QuestionId> {
    match event {
        Event::Wait { question, .. }
        | Event::AnswerReceived { question, .. }
        | Event::AnswerDecided { question, .. }
        | Event::Committed { question, .. }
        | Event::HandedOver { question, .. }
        | Event::Resolved { question, .. }
        | Event::Resumed { question } => Some(*question),
        Event::PushSent { question, .. } | Event::Receipt { question, .. } => *question,
        _ => None,
    }
}

fn plausible(line: &Line) -> bool {
    let own = line.at_ms <= MAX_TIME && line.mono_ms <= MAX_TIME && line.seq <= MAX_TIME;
    own && match &line.event {
        Event::Wait {
            seen_ms,
            expires_ms,
            ..
        } => *seen_ms <= MAX_TIME && *expires_ms <= MAX_TIME,
        _ => true,
    }
}

/// Agents, daemons and devices choose these texts, so they are cut and cleaned
/// before anything prints them.
fn printable(mut line: Line) -> Line {
    match &mut line.event {
        Event::Start { version, .. } => *version = clean(version),
        Event::Gap { source } => *source = word(source),
        Event::Wait {
            agent,
            source,
            kind,
            ..
        } => {
            *agent = clean(agent);
            *source = word(source);
            *kind = word(kind);
        }
        Event::PushResult {
            reason: Some(reason),
            ..
        } => *reason = clean(reason),
        Event::AnswerReceived { surface, .. } | Event::Receipt { surface, .. } => {
            *surface = word(surface);
        }
        Event::DevicePaired { kind, .. } => *kind = word(kind),
        _ => {}
    }
    line
}

pub(super) fn clean(value: &str) -> String {
    text::cut(&text::clean_line(value), MAX_NAME).0
}

/// A machine word such as `claude_hook`; anything else becomes `other`.
pub(super) fn word(value: &str) -> String {
    let plain = !value.is_empty()
        && value.len() <= MAX_WORD
        && value
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'-');
    if plain {
        value.to_ascii_lowercase().replace('-', "_")
    } else {
        "other".to_owned()
    }
}
