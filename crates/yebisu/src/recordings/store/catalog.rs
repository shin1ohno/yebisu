//! What one host has, as its list of changes tells it, and how far that list
//! was read. Kept as one sealed file that is written anew after each page.
use std::collections::{BTreeMap, BTreeSet};
use yebisu_recall::{
    Error, Result,
    codec::{Reader, Writer},
    model::{Event, MAX_TEXT, Moment, Origin, TerminalUid},
    report::Report,
    segment::Segment,
    sync::{Action, Called, Change, FileInfo, FileName},
};

const VERSION: u64 = 1;
/// Files one host may name: ten terminals at work for a year.
pub(crate) const MAX_FILES: usize = 500_000;
/// Terminals forgotten since the list began.
const MAX_FORGOTTEN: usize = 100_000;
/// Names kept of terminals that have no segment any more, or never had.
const MAX_NAMED: usize = 20_000;
/// Wishes of the owner that wait for a host.
const MAX_WISHES: usize = 64;
/// Bytes of the longest name kept.
const MAX_NAME: usize = 400;
/// Bytes of one segment: it unpacks to 64 MiB at most and is smaller than that.
const MAX_SEGMENT: u64 = 64 << 20;
/// Bytes of one index file, as the recorder limits them.
const MAX_INDEX: u64 = 1 << 30;
/// Times a file is fetched that never is what was announced.
const MAX_TRIES: u8 = 3;
/// Grows when this app learns to read more: what an older one refused is then
/// fetched again.
const READER: u64 = 1;
const STALE: u8 = 1;
const REFUSED: u8 = 2;
const NEWER: u8 = 4;

/// One file of the host.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Item {
    pub(crate) len: u64,
    pub(crate) sha256: [u8; 32],
    pub(crate) from: Moment,
    pub(crate) to: Moment,
    /// The list began anew and has not named it again yet.
    pub(crate) stale: bool,
    /// It came as it was announced, and does not read: the host's own fault, so
    /// it is not fetched again.
    pub(crate) refused: bool,
    /// Bytes of it that are on this iPad; not kept, but looked up at start.
    pub(crate) stored: u64,
    /// It is here, and only a newer app can read it.
    pub(crate) newer: bool,
    /// Times it was not what was announced, since the app started.
    pub(crate) tries: u8,
}

impl Item {
    /// All of it is here and was found to be what the host announced.
    pub(crate) fn held(&self) -> bool {
        self.stored == self.len
    }

    /// It is here, and this app can read it as far as is known.
    pub(crate) fn is_open(&self) -> bool {
        self.held() && !self.newer
    }

    pub(crate) fn is_given_up(&self) -> bool {
        self.refused || self.tries >= MAX_TRIES
    }

    /// Still to be fetched.
    pub(crate) fn is_wanted(&self) -> bool {
        !self.held() && !self.is_given_up()
    }
}

/// What a terminal is called, as far as anything here told.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Card {
    pub(crate) name: String,
    pub(crate) address: String,
    pub(crate) program: String,
    pub(crate) origin: Origin,
    pub(crate) paused: bool,
    /// The moment this was true.
    pub(crate) seen: Moment,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Terminal {
    pub(crate) segments: BTreeMap<u32, Item>,
    pub(crate) card: Option<Card>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Catalog {
    pub(crate) cursor: Option<u64>,
    pub(crate) terminals: BTreeMap<TerminalUid, Terminal>,
    pub(crate) texts: BTreeMap<u64, Item>,
    /// Index files that the host merged into others. They are searched until
    /// every file it has now is here: without a connection all text is found.
    pub(crate) merged: BTreeSet<u64>,
    /// Index files up to this number may have text of a forgotten terminal.
    pub(crate) tainted: u64,
    /// What terminals without a segment are called: their text is kept longer
    /// than their replay.
    pub(crate) named: BTreeMap<TerminalUid, Card>,
    /// Nothing of these is taken again, whatever the host says.
    pub(crate) forgotten: BTreeSet<TerminalUid>,
    /// When the list was last read to its end, on this iPad's clock.
    pub(crate) complete_at: Option<Moment>,
    /// What the owner asked of a terminal and the host has not answered.
    pub(crate) wishes: BTreeMap<TerminalUid, Action>,
    /// Segments listed. A list can have half a million, and each new one asks.
    segments: usize,
}

/// What must leave the disk before a page counts as read.
#[derive(Debug, Default, PartialEq, Eq)]
pub(crate) struct Leaving {
    pub(crate) files: Vec<FileName>,
    pub(crate) terminals: Vec<TerminalUid>,
}

impl Catalog {
    fn count(&self) -> usize {
        self.texts.len() + self.segments
    }

    pub(crate) fn item(&self, name: &FileName) -> Option<&Item> {
        match name {
            FileName::Segment { uid, index } => self.terminals.get(uid)?.segments.get(index),
            FileName::Index { id } => self.texts.get(id),
        }
    }

    pub(crate) fn item_mut(&mut self, name: &FileName) -> Option<&mut Item> {
        match name {
            FileName::Segment { uid, index } => {
                self.terminals.get_mut(uid)?.segments.get_mut(index)
            }
            FileName::Index { id } => self.texts.get_mut(id),
        }
    }

    pub(crate) fn items(&self) -> impl Iterator<Item = (FileName, &Item)> {
        let segments = self.terminals.iter().flat_map(|(uid, terminal)| {
            let uid = *uid;
            let named = move |(index, item): (&u32, _)| {
                let index = *index;
                (FileName::Segment { uid, index }, item)
            };
            terminal.segments.iter().map(named)
        });
        let texts = self.texts.iter();
        segments.chain(texts.map(|(id, item)| (FileName::Index { id: *id }, item)))
    }

    /// The list starts from nothing: what it does not name again goes at its
    /// end ([`Self::finish`]).
    pub(crate) fn restart(&mut self) {
        let segments = self.terminals.values_mut();
        let segments = segments.flat_map(|terminal| terminal.segments.values_mut());
        for item in segments.chain(self.texts.values_mut()) {
            item.stale = true;
        }
    }

    /// Takes one change in. After an error the page is not to be counted.
    pub(crate) fn change(&mut self, change: Change, leaving: &mut Leaving) -> Result<()> {
        match change {
            Change::Added(info) => self.add(info, leaving)?,
            Change::Gone(FileName::Index { id })
                if id > self.tainted && self.texts.get(&id).is_some_and(Item::is_open) =>
            {
                self.merged.insert(id);
            }
            Change::Gone(name) => self.drop_file(name, leaving),
            Change::Forgotten(uid) => self.forget(uid, leaving)?,
        }
        Ok(())
    }

    fn add(&mut self, info: FileInfo, leaving: &mut Leaving) -> Result<()> {
        let limit = match info.name {
            FileName::Segment { .. } => MAX_SEGMENT,
            FileName::Index { .. } => MAX_INDEX,
        };
        if info.len > limit {
            return Err(Error::TooLarge {
                what: "file of a recorder",
                got: info.len,
                limit,
            });
        }
        if info.from > info.to || info.len == 0 {
            return Err(Error::Invalid("file of a recorder"));
        }
        if matches!(info.name, FileName::Segment { uid, .. } if self.forgotten.contains(&uid)) {
            return Ok(());
        }
        let mut item = Item {
            len: info.len,
            sha256: info.sha256,
            from: info.from,
            to: info.to,
            stale: false,
            refused: false,
            stored: 0,
            newer: false,
            tries: 0,
        };
        match self.item(&info.name) {
            Some(known) if known.sha256 == item.sha256 && known.len == item.len => {
                item = Item {
                    from: item.from,
                    to: item.to,
                    stale: false,
                    ..*known
                };
            }
            Some(_) => leaving.files.push(info.name.clone()),
            None if self.count() >= MAX_FILES => {
                return Err(Error::TooLarge {
                    what: "list of files",
                    got: MAX_FILES as u64 + 1,
                    limit: MAX_FILES as u64,
                });
            }
            None => {}
        }
        match info.name {
            FileName::Segment { uid, index } => {
                let named = &mut self.named;
                let terminal = self.terminals.entry(uid).or_insert_with(|| Terminal {
                    card: named.remove(&uid),
                    ..Terminal::default()
                });
                let before = terminal.segments.insert(index, item);
                self.segments += usize::from(before.is_none());
            }
            FileName::Index { id } => {
                self.texts.insert(id, item);
            }
        }
        Ok(())
    }

    /// A file goes, and with the last one of a terminal its folder and its key.
    fn drop_file(&mut self, name: FileName, leaving: &mut Leaving) {
        let had = |catalog: &Self, uid| catalog.terminals.contains_key(uid);
        let before = matches!(&name, FileName::Segment { uid, .. } if had(self, uid));
        self.remove(&name);
        if let FileName::Segment { uid, .. } = &name
            && before
            && !had(self, uid)
        {
            leaving.terminals.push(*uid);
        }
        leaving.files.push(name);
    }

    pub(crate) fn remove(&mut self, name: &FileName) {
        match name {
            FileName::Segment { uid, index } => {
                if let Some(terminal) = self.terminals.get_mut(uid) {
                    let had = terminal.segments.remove(index).is_some();
                    self.segments -= usize::from(had);
                    if terminal.segments.is_empty()
                        && let Some(terminal) = self.terminals.remove(uid)
                        && let Some(card) = terminal.card
                    {
                        self.name(*uid, card);
                    }
                }
            }
            FileName::Index { id } => {
                self.texts.remove(id);
                self.merged.remove(id);
            }
        }
    }

    pub(crate) fn is_merged(&self, name: &FileName) -> bool {
        matches!(name, FileName::Index { id } if self.merged.contains(id))
    }

    /// Lets the merged files go once all others are here and read.
    pub(crate) fn settle(&mut self, leaving: &mut Leaving) {
        let texts = self.texts.iter();
        let mut others = texts.filter(|(id, _)| !self.merged.contains(id));
        if others.all(|(_, item)| item.is_open()) {
            self.drop_merged(leaving);
        }
    }

    fn drop_merged(&mut self, leaving: &mut Leaving) {
        for id in std::mem::take(&mut self.merged) {
            self.texts.remove(&id);
            leaving.files.push(FileName::Index { id });
        }
    }

    /// Whether it has names of terminals without a segment.
    pub(crate) fn has_names(&self) -> bool {
        !self.named.is_empty()
    }

    /// Lets go of names that no text here has. `known` has every terminal of the
    /// index files, of which none is missing.
    pub(crate) fn keep_names(&mut self, known: &BTreeSet<TerminalUid>) -> bool {
        let before = self.named.len();
        self.named.retain(|uid, _| known.contains(uid));
        self.named.len() < before
    }

    /// What a terminal is called, or an imported record.
    pub(crate) fn card(&self, uid: TerminalUid) -> Option<&Card> {
        let terminal = self.terminals.get(&uid);
        let own = terminal.and_then(|terminal| terminal.card.as_ref());
        own.or_else(|| self.named.get(&uid))
    }

    /// Keeps the name of a terminal without segments, at the cost of the one
    /// that was seen the longest ago.
    fn name(&mut self, uid: TerminalUid, card: Card) {
        self.named.insert(uid, card);
        if self.named.len() > MAX_NAMED {
            let oldest = self.named.iter().min_by_key(|(_, card)| card.seen);
            if let Some(oldest) = oldest.map(|(uid, _)| *uid) {
                self.named.remove(&oldest);
            }
        }
    }

    /// Keeps a wish until the host has answered it.
    pub(crate) fn wish(&mut self, uid: TerminalUid, action: Action) -> bool {
        let room = self.wishes.len() < MAX_WISHES || self.wishes.contains_key(&uid);
        room && self.wishes.insert(uid, action) != Some(action)
    }

    pub(crate) fn forget(&mut self, uid: TerminalUid, leaving: &mut Leaving) -> Result<()> {
        // A merged file may have its text, and the host writes those that it
        // still has anew.
        self.drop_merged(leaving);
        let newest = self.texts.last_key_value();
        self.tainted = newest.map_or(self.tainted, |(id, _)| self.tainted.max(*id));
        leaving.terminals.push(uid);
        let gone = self.terminals.remove(&uid);
        self.segments -= gone.map_or(0, |terminal| terminal.segments.len());
        self.named.remove(&uid);
        self.wishes.remove(&uid);
        if self.forgotten.len() >= MAX_FORGOTTEN && !self.forgotten.contains(&uid) {
            return Err(Error::Invalid("list of forgotten terminals"));
        }
        self.forgotten.insert(uid);
        Ok(())
    }

    /// The list was read to its end.
    pub(crate) fn finish(&mut self, now: Moment, leaving: &mut Leaving) {
        let stale: Vec<FileName> = self
            .items()
            .filter(|(_, item)| item.stale)
            .map(|(name, _)| name)
            .collect();
        for name in stale {
            self.drop_file(name, leaving);
        }
        self.complete_at = Some(now);
    }

    /// Names of terminals that a report tells and nothing better did.
    pub(crate) fn learn_from(&mut self, report: &Report) -> bool {
        let mut new = false;
        for lane in &report.lanes {
            let row = report.rows.iter().find(|row| row.uid == lane.uid);
            let known = self.terminals.get(&lane.uid);
            if known.is_none_or(|known| known.card.is_some()) {
                continue;
            }
            let card = Card {
                name: short(&lane.terminal),
                address: short(&lane.terminal),
                program: row.map(|row| short(&row.program)).unwrap_or_default(),
                origin: Origin::Core,
                paused: false,
                // Anything read from the recording itself is better.
                seen: Moment(0),
            };
            if let Some(terminal) = self.terminals.get_mut(&lane.uid) {
                terminal.card = Some(card);
                new = true;
            }
        }
        new
    }

    /// Names that the list tells with the index files. Those of a terminal whose
    /// recording was read are better: they know its title and who ran last.
    pub(crate) fn learn(&mut self, named: Vec<Called>) {
        for called in named {
            if self.forgotten.contains(&called.uid) {
                continue;
            }
            let uid = called.uid;
            let has_segments = self.terminals.contains_key(&uid);
            let known = self.card(uid).map(|card| card.seen);
            let is_older = |seen: Moment| has_segments || seen > called.to;
            if known.is_some_and(|seen| seen > Moment(0) && is_older(seen)) {
                continue;
            }
            let mut card = Card::called(&called);
            match self.terminals.get_mut(&uid) {
                Some(terminal) => {
                    card.seen = Moment(0);
                    terminal.card = Some(card);
                }
                None => self.name(uid, card),
            }
        }
    }

    /// Takes the marks off files that only a newer app reads: this may be it.
    pub(crate) fn take_newer(&mut self) -> Vec<FileName> {
        let marked = self.items().filter(|(_, item)| item.newer);
        let names: Vec<FileName> = marked.map(|(name, _)| name).collect();
        for name in &names {
            if let Some(item) = self.item_mut(name) {
                item.newer = false;
            }
        }
        names
    }

    /// Fetches again what was given up.
    pub(crate) fn try_again(&mut self) {
        let segments = self.terminals.values_mut();
        let segments = segments.flat_map(|terminal| terminal.segments.values_mut());
        for item in segments.chain(self.texts.values_mut()) {
            (item.refused, item.tries) = (false, 0);
        }
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(64 + self.count() * 56);
        out.number(VERSION);
        out.number(READER);
        out.optional(self.cursor, |out, cursor| out.number(cursor));
        out.optional(self.complete_at, |out, at| out.number(at.0));
        out.number(self.forgotten.len() as u64);
        for uid in &self.forgotten {
            out.extend_from_slice(&uid.0);
        }
        out.number(self.wishes.len() as u64);
        for (uid, action) in &self.wishes {
            out.extend_from_slice(&uid.0);
            out.push(match action {
                Action::Pause => 0,
                Action::Resume => 1,
                Action::Forget => 2,
            });
        }
        out.number(self.texts.len() as u64);
        for (id, item) in &self.texts {
            out.number(*id);
            write_item(&mut out, item);
        }
        out.number(self.tainted);
        out.number(self.merged.len() as u64);
        for id in &self.merged {
            out.number(*id);
        }
        out.number(self.named.len() as u64);
        for (uid, card) in &self.named {
            out.extend_from_slice(&uid.0);
            write_card(&mut out, card);
        }
        out.number(self.terminals.len() as u64);
        for (uid, terminal) in &self.terminals {
            out.extend_from_slice(&uid.0);
            out.optional(terminal.card.as_ref(), write_card);
            out.number(terminal.segments.len() as u64);
            for (index, item) in &terminal.segments {
                out.number(u64::from(*index));
                write_item(&mut out, item);
            }
        }
        out
    }

    pub(crate) fn decode(bytes: &[u8]) -> Result<Self> {
        const WHAT: &str = "list of files";
        let mut from = Reader::new(bytes);
        let version = from.number(WHAT)?;
        if version != VERSION {
            return Err(Error::Version {
                what: WHAT,
                version: u32::try_from(version).unwrap_or(u32::MAX),
            });
        }
        let is_same_reader = from.number(WHAT)? == READER;
        let mut catalog = Self {
            cursor: from.optional(WHAT, |from| from.number(WHAT))?,
            complete_at: from.optional(WHAT, |from| from.number(WHAT).map(Moment))?,
            ..Self::default()
        };
        for _ in 0..from.count(MAX_FORGOTTEN, WHAT)? {
            catalog.forgotten.insert(TerminalUid(from.array(WHAT)?));
        }
        for _ in 0..from.count(MAX_WISHES, WHAT)? {
            let uid = TerminalUid(from.array(WHAT)?);
            let action = match from.byte(WHAT)? {
                0 => Action::Pause,
                1 => Action::Resume,
                2 => Action::Forget,
                _ => return Err(Error::Invalid(WHAT)),
            };
            catalog.wishes.insert(uid, action);
        }
        for _ in 0..from.count(MAX_FILES, WHAT)? {
            let id = from.number(WHAT)?;
            catalog.texts.insert(id, read_item(&mut from)?);
        }
        catalog.tainted = from.number(WHAT)?;
        for _ in 0..from.count(MAX_FILES, WHAT)? {
            let id = from.number(WHAT)?;
            if !catalog.texts.contains_key(&id) {
                return Err(Error::Invalid(WHAT));
            }
            catalog.merged.insert(id);
        }
        for _ in 0..from.count(MAX_NAMED, WHAT)? {
            let uid = TerminalUid(from.array(WHAT)?);
            catalog.named.insert(uid, read_card(&mut from)?);
        }
        for _ in 0..from.count(MAX_FILES, WHAT)? {
            let uid = TerminalUid(from.array(WHAT)?);
            let mut terminal = Terminal {
                card: from.optional(WHAT, read_card)?,
                ..Terminal::default()
            };
            for _ in 0..from.count(MAX_FILES, WHAT)? {
                let index = from.number(WHAT)?;
                let index = u32::try_from(index).map_err(|_| Error::Invalid(WHAT))?;
                terminal.segments.insert(index, read_item(&mut from)?);
            }
            catalog.segments += terminal.segments.len();
            catalog.terminals.insert(uid, terminal);
        }
        if !is_same_reader {
            catalog.try_again();
        }
        if from.is_empty() {
            Ok(catalog)
        } else {
            Err(Error::Invalid(WHAT))
        }
    }
}

fn write_item(out: &mut Vec<u8>, item: &Item) {
    out.number(item.len);
    out.extend_from_slice(&item.sha256);
    out.number(item.from.0);
    out.number(item.to.since(item.from));
    let flag = |is_set: bool, flag: u8| if is_set { flag } else { 0 };
    out.push(flag(item.stale, STALE) | flag(item.refused, REFUSED) | flag(item.newer, NEWER));
}

fn read_item(from: &mut Reader<'_>) -> Result<Item> {
    const WHAT: &str = "file of a recorder";
    let len = from.number(WHAT)?;
    let sha256 = from.array(WHAT)?;
    let begins = Moment(from.number(WHAT)?);
    let to = begins.plus(from.number(WHAT)?);
    let flags = from.byte(WHAT)?;
    Ok(Item {
        len,
        sha256,
        from: begins,
        to,
        stale: flags & STALE != 0,
        refused: flags & REFUSED != 0,
        stored: 0,
        newer: flags & NEWER != 0,
        tries: 0,
    })
}

fn write_card(out: &mut Vec<u8>, card: &Card) {
    for text in [&card.name, &card.address, &card.program] {
        out.text(text);
    }
    out.push(match card.origin {
        Origin::Core => 0,
        Origin::Herdr1 => 1,
        Origin::ClaudeRecord => 2,
        Origin::CodexRecord => 3,
    });
    out.push(u8::from(card.paused));
    out.number(card.seen.0);
}

fn read_card(from: &mut Reader<'_>) -> Result<Card> {
    const WHAT: &str = "name of a terminal";
    let mut text = || Ok::<_, Error>(from.text(MAX_TEXT, WHAT)?.to_owned());
    let (name, address, program) = (text()?, text()?, text()?);
    Ok(Card {
        name,
        address,
        program,
        origin: match from.byte(WHAT)? {
            0 => Origin::Core,
            1 => Origin::Herdr1,
            2 => Origin::ClaudeRecord,
            3 => Origin::CodexRecord,
            _ => return Err(Error::Invalid(WHAT)),
        },
        paused: from.byte(WHAT)? != 0,
        seen: Moment(from.number(WHAT)?),
    })
}

/// The start of a text, on one line: a program chose it.
pub(crate) fn short(text: &str) -> String {
    let end = text.floor_char_boundary(MAX_NAME);
    let plain = |c: char| if c.is_control() { ' ' } else { c };
    text[..end]
        .chars()
        .map(plain)
        .collect::<String>()
        .trim()
        .to_owned()
}

impl Card {
    /// What the host says of one whose text it has. A session record that nobody
    /// named goes by its folder: its address is a number.
    fn called(called: &Called) -> Self {
        let folder = match called.origin {
            Origin::ClaudeRecord | Origin::CodexRecord => base(called.cwd.trim_end_matches('/')),
            Origin::Core | Origin::Herdr1 => "",
        };
        let names = [&called.name, folder, &called.address].map(short);
        let mut names = names.into_iter().filter(|name| !name.is_empty());
        Self {
            name: names.next().unwrap_or_default(),
            address: short(&called.address),
            program: short(base(&called.program)),
            origin: called.origin,
            paused: false,
            // One without any moment is still better than none.
            seen: called.to.max(Moment(1)),
        }
    }

    /// What a segment says at its end.
    pub(crate) fn of(segment: &Segment) -> Self {
        let mut card = Self {
            seen: segment.head().last.at,
            ..Self::default()
        };
        let (mut named, mut title, mut started, mut shown) = (None, None, None, None);
        for entry in segment.entries().map_while(Result::ok) {
            match entry.event {
                Some(Event::Record(record)) => {
                    named = record.name.filter(|name| !name.is_empty());
                    started = record.argv.first().map(|program| base(program).to_owned());
                    card.address = short(&record.address);
                    card.origin = record.origin;
                }
                Some(Event::Title(text)) => title = Some(text).filter(|text| !text.is_empty()),
                Some(Event::Foreground(program)) => shown = program.map(|one| one.name),
                Some(Event::Paused) => card.paused = true,
                Some(Event::Resumed) => card.paused = false,
                _ => {}
            }
        }
        let name = named.or(title).as_deref().map(short);
        card.name = name
            .filter(|name| !name.is_empty())
            .unwrap_or_else(|| card.address.clone());
        let program = shown.filter(|name| !name.is_empty()).or(started);
        card.program = program.as_deref().map(short).unwrap_or_default();
        card
    }
}

fn base(program: &str) -> &str {
    program.rsplit('/').next().unwrap_or(program)
}

#[cfg(test)]
#[path = "catalog_tests.rs"]
mod tests;
