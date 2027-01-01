//! One record file in one pass: from where the last pass stopped to its end.
//!
//! Whatever of a file is not imported is told: as a fact at the place where it
//! is missing, or, where nothing is known of the record, in the pass.

use super::{
    Agent, FactKind, Voice,
    around::{Around, PREAMBLE, directory, with_row},
    carry::{Carry, MAX_TITLE, shown_name},
    claude, clock, codex,
    cursor::Cursor,
    facts::Watch,
    find::{Found, Kind, Mark},
    json::{Raw, Text, field, inside, small},
    lines::{Lines, Next},
    out::Out,
    proof::Position,
    recent, text, tool,
    work::{Work, is_quiet},
};
use std::{borrow::Cow, io};
use yebisu_recall::model::{HostId, Moment, Record, TerminalUid};

pub(super) enum Done {
    Read,
    /// The receiver does not want it. `blind` when nobody could tell it where
    /// the record is from.
    Unwanted {
        blind: bool,
    },
    /// The owner forgot this record before it was found.
    Forgotten,
    /// Nothing to do: the file may still be being written, it is gone, or it is
    /// as unreadable as it was.
    Nothing,
}

/// Why reading a file stopped.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Halt {
    End,
    /// The last line has no end, and may get one.
    Wait,
    /// The pass has read enough.
    Limit,
}

/// One file in one pass.
pub(super) struct Reader<'a> {
    pub host: HostId,
    pub found: &'a Found,
    pub cursor: Cursor,
    /// The name of a Codex thread, from another file.
    pub name: Option<&'a String>,
    /// Only what happened in this time is wanted.
    pub only: Option<(Moment, Moment)>,
    pub around: Around<'a>,
}

impl Reader<'_> {
    pub(super) fn read(&mut self, out: &mut Out<'_>, work: &mut Work) -> Done {
        let before = self.cursor.uid;
        let (file, mark) = match self.around.root.open_file(&self.found.path) {
            Ok(Some(opened)) => opened,
            // Gone or replaced since it was listed: the next pass sees it.
            Ok(None) => return Done::Nothing,
            Err(_) => return self.closed(Mark::default(), out, work),
        };
        if self.found.kind == Kind::Output && !is_quiet(mark) {
            return Done::Nothing;
        }
        let is_started = self.cursor.at.offset > 0;
        let whole = self.cursor.seen.may_be_edited(mark);
        let packed = self.found.packed;
        let mut lines = match Lines::open(file, mark, packed, &self.cursor.at, whole, work) {
            Ok(Some(lines)) if is_started => lines,
            Ok(_) => {
                // New, or another file under the same name.
                self.cursor = Cursor {
                    agent: self.found.agent,
                    generation: self.cursor.generation + u32::from(is_started),
                    ..Cursor::default()
                };
                let Some(is_ready) = self.start(mark, out, work) else {
                    return Done::Nothing;
                };
                if !is_ready {
                    // Nothing in it has a moment yet; look again when it grows.
                    self.cursor.uid = before;
                    self.cursor.seen = mark;
                    return Done::Read;
                }
                match self.open(work) {
                    Some(lines) => self.near(lines),
                    None => return Done::Nothing,
                }
            }
            Err(_) => return self.closed(mark, out, work),
        };
        self.titles(out);
        let from = lines.offset();
        let record = match self.begin(before, from, out, work) {
            Ok(record) => record,
            Err(done) => return done,
        };
        // A last line without an end is read again when it has one, and must
        // find everything as it is now.
        let mut settled = None;
        let ended = match self.found.kind {
            Kind::Output => self.plain(&mut lines, mark, out, work),
            Kind::Main | Kind::SubAgent => self.rows(&mut lines, mark, &mut settled, out, work),
        };
        self.cursor.at = lines.position();
        let halt = ended.unwrap_or_else(|_| {
            // What was read is good; the rest will not get better until the
            // file changes.
            out.pass.unreadable += 1;
            self.unread(lines.offset(), self.left(mark, lines.offset()), out);
            Halt::End
        });
        let passed = lines.offset() - from;
        let is_nobodys = self.found.agent == Agent::Codex && !self.cursor.carry.inherit.header_seen;
        if is_nobodys && passed > 0 {
            // Without its own header a rollout does not say whose words it has.
            self.unread(from, Some(passed), out);
        }
        out.pass.more |= halt == Halt::Limit;
        self.cursor.told_unread = false;
        self.cursor.waiting = halt == Halt::Wait;
        self.cursor.seen = if halt == Halt::Limit {
            mark.unfinished()
        } else {
            mark
        };
        let now = self.cursor.carry.record(self.found);
        if now != record {
            out.sink.record(out.place.uid, &now);
        }
        if let Some(settled) = settled {
            self.cursor.carry = settled;
        }
        Done::Read
    }

    /// The file from its start. `None` when it cannot be opened again.
    fn open(&self, work: &mut Work) -> Option<Lines> {
        let (file, mark) = self.around.root.open_file(&self.found.path).ok()??;
        let start = Position::default();
        Lines::open(file, mark, self.found.packed, &start, false, work).ok()?
    }

    /// The same file from where the wanted time begins, when a part of it is wanted
    /// and its lines are in the order of time.
    fn near(&self, lines: Lines) -> Lines {
        let Some((from, _)) = self.only.filter(|_| self.found.agent == Agent::Claude) else {
            return lines;
        };
        let opened = self.around.root.open_file(&self.found.path);
        let Some((file, mark)) = opened.ok().flatten() else {
            return lines;
        };
        recent::begin(file, mark, from).unwrap_or(lines)
    }

    /// Bytes from `offset` on, where that can be known.
    fn left(&self, mark: Mark, offset: u64) -> Option<u64> {
        (!self.found.packed).then(|| mark.size.saturating_sub(offset))
    }

    /// The file is there and cannot be read. The receiver is told once, where
    /// the reading has stopped; `seen` is the file if only a change can help.
    fn closed(&mut self, seen: Mark, out: &mut Out<'_>, work: &mut Work) -> Done {
        out.pass.unreadable += 1;
        if self.cursor.told_unread {
            let is_same = self.cursor.seen == seen;
            self.cursor.seen = seen;
            return if is_same { Done::Nothing } else { Done::Read };
        }
        let before = self.cursor.uid;
        let offset = self.cursor.at.offset;
        self.cursor.agent = self.found.agent;
        if self.cursor.carry.created == Moment(0) {
            self.cursor.carry.created = self.found.mark.moment();
            self.cursor.carry.last = self.cursor.carry.created;
        }
        if let Err(done) = self.begin(before, offset, out, work) {
            return done;
        }
        self.unread(offset, self.left(self.found.mark, offset), out);
        self.cursor.told_unread = true;
        self.cursor.seen = seen;
        Done::Read
    }

    /// Tells the receiver what follows, if it wants it at all.
    fn begin(
        &mut self,
        before: Option<TerminalUid>,
        from: u64,
        out: &mut Out<'_>,
        work: &mut Work,
    ) -> Result<Record, Done> {
        let directories = self.directories(out, work);
        let carry = &mut self.cursor.carry;
        if carry.cwd.is_empty()
            && let Some(first) = directories.iter().flatten().next()
        {
            carry.cwd.clone_from(first);
        }
        let uid = TerminalUid::new(
            self.host,
            self.found.agent.source(),
            &self.found.id,
            carry.created,
        );
        if self.around.state.is_some_and(|state| state.is_barred(uid)) {
            return Err(Done::Forgotten);
        }
        let record = carry.record(self.found);
        for directory in &directories {
            if !out.sink.wants(&record, directory.as_deref()) {
                out.pass.unwanted += 1;
                let blind = directory.is_none();
                return Err(Done::Unwanted { blind });
            }
        }
        // Where the last pass stopped.
        let here = Some(&carry.places.here).filter(|here| !here.is_empty());
        carry.places.refused = here.is_some_and(|here| !out.sink.wants(&record, Some(here)));
        if let Some(before) = before.filter(|before| *before != uid) {
            out.sink.forget(before);
        }
        self.cursor.uid = Some(uid);
        out.place.uid = uid;
        out.sink.begin(uid, &record, from);
        Ok(record)
    }

    /// Where this record is from: the directory it began in, or all of those
    /// the record above it worked in.
    fn directories(&mut self, out: &Out<'_>, work: &mut Work) -> Vec<Option<String>> {
        let own = &self.cursor.carry.cwd;
        if self.found.kind != Kind::Output && !own.is_empty() {
            return vec![Some(own.clone())];
        }
        match &self.found.parent {
            Some(parent) => self.around.directories(parent, out.mask, work),
            None => vec![None],
        }
    }

    /// Finds the first moment and the directory: the record's identity must be
    /// known before its first line is told. False when it is too early for one,
    /// `None` when the file cannot be opened again.
    fn start(&mut self, mark: Mark, out: &Out<'_>, work: &mut Work) -> Option<bool> {
        if self.found.kind == Kind::Output {
            self.cursor.carry.created = mark.moment();
            return Some(true);
        }
        let mut lines = self.open(work)?;
        let first = work.aside(|work| first_words(&mut lines, out.latest, work));
        let carry = &mut self.cursor.carry;
        if let Some(directory) = first.directory {
            carry.cwd = shown_name(&directory, out.mask);
        }
        Some(if let Some(moment) = first.moment {
            carry.created = moment;
            true
        } else if first.has_content && is_quiet(mark) {
            // It will not say when it was. The file does, more or less.
            carry.created = mark.moment();
            carry.last = carry.created;
            true
        } else {
            self.cursor.waiting = first.has_content;
            false
        })
    }

    /// Titles that are written beside the record.
    fn titles(&mut self, out: &mut Out<'_>) {
        let title = &mut self.cursor.carry.title;
        if let Some(name) = self.name.filter(|name| !name.is_empty()) {
            title.custom.clone_from(name);
        }
        if self.found.kind == Kind::SubAgent && title.task.is_empty() {
            const MAX_META: u64 = 64 << 10;
            let meta = self
                .found
                .path
                .strip_suffix(".jsonl")
                .map(|stem| format!("{stem}.meta.json"));
            let read = meta.and_then(|path| self.around.root.open_file(&path).ok()?);
            let Some((file, _)) = read.filter(|(_, mark)| mark.size <= MAX_META) else {
                return;
            };
            let mut text = String::new();
            let mut file = io::Read::take(file, MAX_META);
            if io::Read::read_to_string(&mut file, &mut text).is_ok()
                && let Ok(meta) = serde_json::from_str::<&Raw>(&text)
                && let Some(task) = field(meta, "description").and_then(inside)
            {
                title.task = out.clip(Text::escaped(task), MAX_TITLE);
            }
        }
    }

    /// A record of JSON lines. Leaves in `settled` how things stood before a last
    /// line without an end.
    fn rows(
        &mut self,
        lines: &mut Lines,
        mark: Mark,
        settled: &mut Option<Carry>,
        out: &mut Out<'_>,
        work: &mut Work,
    ) -> io::Result<Halt> {
        let mut outputs = codex::Outputs::default();
        loop {
            if work.is_spent() {
                return Ok(Halt::Limit);
            }
            let (offset, line, size) = match lines.next(work)? {
                Next::Line { offset, bytes } => {
                    let size = bytes.len() as u64;
                    (offset, bytes, size)
                }
                Next::TooLong { offset, bytes } => {
                    self.too_long(offset, bytes, out);
                    continue;
                }
                Next::Full { offset, bytes } => {
                    self.unread(offset, bytes, out);
                    return Ok(Halt::End);
                }
                Next::End { bytes: 0, .. } => return Ok(Halt::End),
                Next::End { .. } if !is_quiet(mark) => return Ok(Halt::Wait),
                Next::End {
                    offset,
                    rest,
                    bytes,
                } => {
                    *settled = Some(self.cursor.carry.clone());
                    if rest.is_empty() {
                        self.too_long(offset, bytes, out);
                        return Ok(Halt::End);
                    }
                    (offset, rest, bytes)
                }
            };
            let latest = self.only.map(|(_, to)| to);
            // Some lines are written a little before older ones.
            if latest.is_some_and(|to| self.cursor.carry.last > to.plus(60_000)) {
                return Ok(Halt::End);
            }
            out.pass.rows += 1;
            out.start_line(line.len());
            let row = decoded(line);
            let row = row.trim_end();
            let carry = &mut self.cursor.carry;
            let is_read = row.is_empty()
                || match self.found.agent {
                    Agent::Claude => claude::read(row, offset, self.found, carry, out),
                    Agent::Codex => codex::read(row, offset, self.found, carry, &mut outputs, out),
                };
            if !is_read {
                out.pass.damaged += 1;
                self.unread(offset, Some(size), out);
            }
            if settled.is_some() {
                return Ok(Halt::End);
            }
        }
    }

    fn too_long(&self, offset: u64, bytes: u64, out: &mut Out<'_>) {
        out.pass.rows += 1;
        out.pass.too_long += 1;
        self.unread(offset, Some(bytes), out);
    }

    fn unread(&self, offset: u64, bytes: Option<u64>, out: &mut Out<'_>) {
        out.fact_at(self.cursor.carry.last, offset, FactKind::Unread { bytes });
    }

    /// A tool's output as it was: text, or JSON blocks of text.
    fn plain(
        &mut self,
        lines: &mut Lines,
        mark: Mark,
        out: &mut Out<'_>,
        work: &mut Work,
    ) -> io::Result<Halt> {
        let carry = &mut self.cursor.carry;
        carry.last = carry.last.max(mark.moment());
        out.place.at = carry.last;
        let is_json = self.found.path.ends_with(".json");
        let mut held = Held {
            text: String::new(),
            from: lines.offset(),
        };
        // A pass stops only between two pieces, so that a line's place does not
        // depend on where one stopped.
        let mut is_between = true;
        let ended = loop {
            if is_between && work.is_spent() {
                break Ok(Halt::Limit);
            }
            match lines.next(work) {
                Ok(Next::Line { offset, bytes }) => {
                    out.pass.rows += 1;
                    is_between = held.add(offset, &decoded(bytes), is_json, out);
                }
                Ok(Next::TooLong { offset, bytes }) => {
                    held.say_all(out);
                    is_between = true;
                    self.too_long(offset, bytes, out);
                }
                Ok(Next::Full { offset, bytes }) => {
                    held.say_all(out);
                    self.unread(offset, bytes, out);
                    break Ok(Halt::End);
                }
                Ok(Next::End {
                    offset,
                    rest,
                    bytes,
                }) => {
                    if !rest.is_empty() {
                        held.add(offset, &decoded(rest), is_json, out);
                        lines.take_rest();
                    } else if bytes > 0 {
                        held.say_all(out);
                        self.too_long(offset, bytes, out);
                    }
                    break Ok(Halt::End);
                }
                Err(error) => break Err(error),
            }
        };
        // What waits was read, however the reading ended.
        held.say_all(out);
        ended
    }
}

/// What the lines at the start of a record say about all of it.
#[derive(Default)]
struct First {
    moment: Option<Moment>,
    directory: Option<String>,
    /// Something in it would be missing if the record were not imported.
    has_content: bool,
}

fn first_words(lines: &mut Lines, latest: Moment, work: &mut Work) -> First {
    let mut first = First::default();
    // The first date can be far behind; the directory has to be near the start.
    while first.moment.is_none() || (first.directory.is_none() && lines.offset() < PREAMBLE) {
        let line = match lines.next(work) {
            Ok(Next::Line { bytes, .. }) => bytes,
            Ok(Next::TooLong { .. }) => {
                first.has_content = true;
                continue;
            }
            Ok(Next::End { bytes: 0, .. }) => break,
            Ok(Next::End { rest, .. }) if !rest.is_empty() => rest,
            // What is wrong here is told when it is read.
            Ok(Next::End { .. } | Next::Full { .. }) | Err(_) => {
                first.has_content = true;
                break;
            }
        };
        let is_blank = line.trim_ascii().is_empty();
        let is_json = with_row(line, |row| {
            first.moment = first.moment.or_else(|| {
                let moment = clock::moment(&small(field(row, "timestamp"))?)?;
                (moment <= latest).then_some(moment)
            });
            if first.directory.is_none() {
                first.directory = directory(row).map(Cow::into_owned);
            }
            first.has_content |= field(row, "message").is_some() || field(row, "payload").is_some();
        });
        first.has_content |= is_json.is_none() && !is_blank;
    }
    first
}

/// Lines of a plain file that wait to be masked together.
struct Held {
    text: String,
    from: u64,
}

impl Held {
    /// True when nothing waits any more.
    fn add(&mut self, offset: u64, line: &str, is_json: bool, out: &mut Out<'_>) -> bool {
        if self.text.is_empty() {
            self.from = offset;
        }
        // One JSON value on one line is how these are written.
        if is_json && let Ok(content) = serde_json::from_str::<&Raw>(line) {
            self.say_all(out);
            out.place.seq = offset;
            tool::output(content, out, &mut Watch::Nothing);
            return true;
        }
        self.text.push_str(line);
        if self.text.len() >= text::PIECE
            && let Some(cut) = text::line_cut(&self.text)
                .or_else(|| (self.text.len() >= text::MAX_PIECE).then_some(self.text.len()))
        {
            out.place.seq = self.from;
            let whole = Text::plain(&self.text[..cut]);
            out.say(Voice::ToolOutput, "", whole, &mut Watch::Nothing);
            self.text.drain(..cut);
            // What is left is the start of a key block. Its place is the line
            // that made the piece full.
            self.from = offset;
        }
        self.text.is_empty()
    }

    fn say_all(&mut self, out: &mut Out<'_>) {
        out.place.seq = self.from;
        let whole = Text::plain(&self.text);
        out.say(Voice::ToolOutput, "", whole, &mut Watch::Nothing);
        self.text.clear();
    }
}

/// A line as text. These programs write UTF-8; a byte that is not, from a torn
/// write, becomes `?` in place, so that no copy is needed.
pub(super) fn decoded(bytes: &mut [u8]) -> Cow<'_, str> {
    let mut at = 0;
    while let Err(error) = std::str::from_utf8(&bytes[at..]) {
        let bad = at + error.valid_up_to();
        let len = error.error_len().unwrap_or(bytes.len() - bad).max(1);
        bytes[bad..bad + len].fill(b'?');
        at = bad;
    }
    String::from_utf8_lossy(bytes)
}
