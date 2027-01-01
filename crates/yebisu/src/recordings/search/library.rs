//! The files that can be searched, opened as they are needed.
//!
//! Index files hold most of the text. What an open one keeps in memory is a few
//! thousandths of its text, so they stay open, up to a limit: beyond that those
//! used last do. Whose text each has is known without opening it. A segment that
//! no index file covers is read into [`Lines`], which takes long, so those of the
//! last search stay in memory, up to a limit too.
use super::file::{Lines, Text};
use crate::{
    Result,
    recordings::{
        shared::{Shared, lock},
        store::{
            Bad, Shelf, Store,
            catalog::{Card, Item},
            paged::Blocks,
        },
    },
};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{Arc, Mutex},
};
use yebisu_recall::{
    index::{Extent, IndexFile, Stream},
    model::{HostId, Moment, Origin, TerminalUid},
    segment::Segment,
    sync::FileName,
};

/// Bytes of text read out of segments that are kept between searches.
const KEPT: usize = 32 << 20;
/// Bytes of index files kept between searches.
const BLOCKS: usize = 32 << 20;
/// Bytes of the directories of open index files: of 100 to 200 full ones.
const OPEN: usize = 64 << 20;
/// Bytes of what is known of one host's index files while they are closed: of
/// 300,000 terminals in a file. More is no recorder's.
const KNOWN: usize = 16 << 20;

/// One file with text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Volume {
    /// Its number in the library, the same for as long as it is the same text.
    pub(crate) id: u64,
    pub(crate) host: HostId,
    pub(crate) name: FileName,
    /// The first and the last moment of the text, of one terminal's text when
    /// only that was asked for.
    pub(crate) from: Moment,
    pub(crate) to: Moment,
    /// Bytes of text, about.
    pub(crate) bytes: u64,
    /// The text before a segment is searched too, so what stood on the screen at
    /// its start is not said again.
    follows: bool,
}

impl Volume {
    pub(crate) fn extent(&self) -> Extent {
        Extent {
            id: self.id,
            last: self.to,
            bytes: self.bytes,
        }
    }
}

/// All text here, the newest first, and how many files did not open.
#[derive(Clone, Default)]
pub(crate) struct Volumes {
    pub(crate) all: Arc<[Volume]>,
    pub(crate) damaged: u32,
}

pub(crate) struct Library {
    open: Mutex<Open>,
    /// Held while a segment is unpacked and read: one at a time, however many
    /// threads search, for that can take 60 MB until it is text.
    desk: Mutex<()>,
    blocks: Arc<Blocks>,
}

impl Default for Library {
    fn default() -> Self {
        Self {
            open: Mutex::new(Open {
                most: OPEN,
                ..Open::default()
            }),
            desk: Mutex::default(),
            blocks: Arc::new(Blocks::new(BLOCKS)),
        }
    }
}

type Key = (HostId, FileName, bool);

#[derive(Default)]
struct Open {
    /// Numbers given to files; none is given twice.
    numbers: BTreeMap<Key, u64>,
    next: u64,
    /// Index files that are open, and when each was used last.
    indexes: BTreeMap<(HostId, u64), (u64, Arc<Text>)>,
    /// What is in each index file that opened once.
    known: BTreeMap<(HostId, u64), Arc<Contents>>,
    /// Text of segments, by the volume's number, and when it was used last.
    lines: BTreeMap<u64, (u64, Arc<Text>)>,
    weight: usize,
    clock: u64,
    /// Bytes of open index files that stay open.
    most: usize,
    /// The list made last, and of which shelves.
    listed: Option<(Vec<(HostId, u64)>, Volumes)>,
}

/// Whose text an index file has.
pub(crate) struct Contents {
    streams: Vec<Stream>,
    span: (Moment, Moment),
    text: u64,
}

impl Contents {
    fn stream(&self, uid: TerminalUid) -> Option<&Stream> {
        let at = self.streams.binary_search_by_key(&uid, |one| one.uid);
        self.streams.get(at.ok()?)
    }

    fn weight(&self) -> usize {
        self.streams.capacity() * size_of::<Stream>() + size_of::<Self>()
    }
}

impl Open {
    fn number(&mut self, key: Key) -> u64 {
        let next = &mut self.next;
        *self.numbers.entry(key).or_insert_with(|| {
            *next += 1;
            *next
        })
    }

    fn kept(&mut self, volume: &Volume) -> Option<Arc<Text>> {
        self.clock += 1;
        let kept = match volume.name {
            FileName::Index { id } => self.indexes.get_mut(&(volume.host, id)),
            FileName::Segment { .. } => self.lines.get_mut(&volume.id),
        };
        let (used, text) = kept?;
        *used = self.clock;
        Some(Arc::clone(text))
    }

    /// Closes index files that were not used for long.
    fn close_some(&mut self) {
        let weights = self.indexes.values().map(|(_, text)| text.weight());
        let mut weight: usize = weights.sum();
        while weight > self.most && self.indexes.len() > 1 {
            let oldest = self.indexes.iter().min_by_key(|(_, (used, _))| *used);
            let Some(oldest) = oldest.map(|(key, _)| *key) else {
                break;
            };
            let closed = self.indexes.remove(&oldest);
            weight -= closed.map_or(0, |(_, text)| text.weight());
        }
    }

    /// Bytes of what is known of a host's files.
    fn known_of(&self, host: HostId) -> usize {
        let own = self.known.range((host, 0)..=(host, u64::MAX));
        own.map(|(_, contents)| contents.weight()).sum()
    }

    fn weigh(&mut self) {
        self.weight = self.lines.values().map(|(_, text)| text.weight()).sum();
    }
}

/// When a terminal's text in index files begins and ends, for each file.
type Covered = BTreeMap<TerminalUid, Vec<(Moment, Moment)>>;

/// Whether an index file has the text of a segment. A file has whole segments,
/// but not always a line in each: then the segment is read, and tells nothing
/// that is not known.
fn is_covered(covered: &[(Moment, Moment)], item: &Item) -> bool {
    let has = |(first, last): &(Moment, Moment)| *first <= item.to && *last > item.from;
    covered.iter().any(has)
}

/// The segments of a host whose text only they have, and whether each follows
/// text that is here.
fn uncovered(shelf: &Shelf, covered: &Covered) -> Vec<(FileName, bool, Item)> {
    let mut found = Vec::new();
    for (uid, terminal) in &shelf.catalog.terminals {
        let covered = covered.get(uid).map_or(&[][..], Vec::as_slice);
        // The last segment whose text is here.
        let mut before = None;
        for (index, item) in &terminal.segments {
            let is_covered = is_covered(covered, item);
            if !is_covered && item.is_open() {
                let name = FileName::Segment {
                    uid: *uid,
                    index: *index,
                };
                let follows = before.is_some_and(|before: u32| before + 1 == *index);
                found.push((name, follows, *item));
            }
            if is_covered || item.is_open() {
                before = Some(*index);
            }
        }
    }
    found
}

impl Library {
    /// Every file with text that is here.
    pub(crate) fn volumes(&self, shared: &Shared, store: &Store) -> Volumes {
        let shelves: Vec<(HostId, u64)> = store
            .ids()
            .into_iter()
            .filter_map(|id| Some((id, store.with(id, |shelf| shelf.revision)?)))
            .collect();
        if let Some((of, volumes)) = &lock(&self.open).listed
            && *of == shelves
        {
            // What did not open was counted once.
            return Volumes {
                damaged: 0,
                ..volumes.clone()
            };
        }
        let mut found = Vec::new();
        let mut damaged = 0;
        for (host, _) in &shelves {
            let (covered, bad) = self.list_indexes(shared, store, *host, &mut found);
            damaged += bad;
            let segments = store.with(*host, |shelf| uncovered(shelf, &covered));
            let mut open = lock(&self.open);
            let volume = |(name, follows, item): (FileName, bool, Item)| Volume {
                id: open.number((*host, name.clone(), follows)),
                host: *host,
                name,
                from: item.from,
                to: item.to,
                bytes: item.len,
                follows,
            };
            found.extend(segments.into_iter().flatten().map(volume));
        }
        found.sort_by_key(|one: &Volume| std::cmp::Reverse((one.to, one.from, one.id)));
        let volumes = Volumes {
            all: found.into(),
            damaged,
        };
        lock(&self.open).listed = Some((shelves, volumes.clone()));
        volumes
    }

    /// Opens the index files of a host. Returns whose text they have.
    fn list_indexes(
        &self,
        shared: &Shared,
        store: &Store,
        host: HostId,
        found: &mut Vec<Volume>,
    ) -> (Covered, u32) {
        let held = store.with(host, |shelf| {
            let texts = shelf.catalog.texts.iter();
            let held = texts.filter(|(_, item)| item.is_open());
            held.map(|(id, _)| *id).collect::<Vec<_>>()
        });
        let mut covered = Covered::new();
        let mut damaged = 0;
        for id in held.unwrap_or_default() {
            let name = FileName::Index { id };
            let Some(contents) = self.look(shared, store, host, id) else {
                damaged += u32::from(store.misses(host, &name));
                continue;
            };
            for stream in &contents.streams {
                let own = covered.entry(stream.uid).or_default();
                own.push((stream.first, stream.last));
            }
            let (from, to) = contents.span;
            found.push(Volume {
                id: lock(&self.open).number((host, name.clone(), false)),
                host,
                name,
                from,
                to,
                bytes: contents.text,
                follows: false,
            });
        }
        (covered, damaged)
    }

    /// What is in an index file. One that does not read is dropped.
    pub(crate) fn look(
        &self,
        shared: &Shared,
        store: &Store,
        host: HostId,
        id: u64,
    ) -> Option<Arc<Contents>> {
        let known = || lock(&self.open).known.get(&(host, id)).cloned();
        known().or_else(|| {
            self.index(shared, store, host, id).ok()?;
            known()
        })
    }

    /// Every terminal and record that the index files of a host have text of;
    /// `None` when one of them is not here or does not read.
    pub(crate) fn uids(
        &self,
        shared: &Shared,
        store: &Store,
        host: HostId,
    ) -> Option<BTreeSet<TerminalUid>> {
        let texts = store.with(host, |shelf| {
            let texts = shelf.catalog.texts.iter();
            let own = texts.filter(|(id, _)| !shelf.catalog.merged.contains(id));
            own.map(|(id, item)| item.is_open().then_some(*id))
                .collect::<Option<Vec<_>>>()
        });
        let mut uids = BTreeSet::new();
        for id in texts.flatten()? {
            let contents = self.look(shared, store, host, id)?;
            uids.extend(contents.streams.iter().map(|stream| stream.uid));
        }
        Some(uids)
    }

    /// The text of one terminal, or of one imported record, the oldest first.
    pub(crate) fn of(&self, shared: &Shared, store: &Store, uid: TerminalUid) -> Vec<Volume> {
        if store.is_forgotten(uid) {
            return Vec::new();
        }
        let volumes = self.volumes(shared, store);
        let mine = volumes.all.iter().filter_map(|volume| match volume.name {
            FileName::Segment { uid: of, .. } => (of == uid).then(|| volume.clone()),
            FileName::Index { id } => {
                let contents = lock(&self.open).known.get(&(volume.host, id)).cloned()?;
                let stream = contents.stream(uid)?;
                Some(Volume {
                    from: stream.first,
                    to: stream.last,
                    ..volume.clone()
                })
            }
        });
        let mut mine: Vec<Volume> = mine.collect();
        mine.sort_by_key(|one| (one.from, one.to));
        mine
    }

    /// What kind of recording a text is of that no replay is of; `None` when
    /// there is no such text here.
    pub(crate) fn origin(
        &self,
        shared: &Shared,
        store: &Store,
        uid: TerminalUid,
    ) -> Option<Origin> {
        self.of(shared, store, uid).iter().find_map(|volume| {
            let FileName::Index { id } = volume.name else {
                return None;
            };
            let contents = lock(&self.open).known.get(&(volume.host, id)).cloned()?;
            contents.stream(uid).map(|stream| stream.origin)
        })
    }

    /// An open index file. One that does not read is dropped.
    fn index(&self, shared: &Shared, store: &Store, host: HostId, id: u64) -> Result<Arc<Text>> {
        let name = FileName::Index { id };
        {
            let mut open = lock(&self.open);
            open.clock += 1;
            let clock = open.clock;
            if let Some((used, text)) = open.indexes.get_mut(&(host, id)) {
                *used = clock;
                return Ok(Arc::clone(text));
            }
        }
        let opened = store
            .open_paged(host, &name, &self.blocks)
            .and_then(|file| Ok(IndexFile::open(file)?))
            .and_then(|file| {
                // An empty one is no recorder's.
                let empty = yebisu_recall::Error::Invalid("index file");
                let contents = Contents {
                    streams: file.streams().to_vec(),
                    span: file.span().ok_or(empty)?,
                    text: file.text_bytes(),
                };
                Ok((Arc::new(contents), file))
            });
        if let Err(error) = &opened {
            self.failed(shared, store, host, &name, error);
        }
        let (contents, file) = opened?;
        let mut open = lock(&self.open);
        if !store.holds(host, &name) {
            return Err(gone());
        }
        let is_new = !open.known.contains_key(&(host, id));
        if is_new && open.known_of(host) + contents.weight() > KNOWN {
            drop(open);
            let bad = Bad::Unreadable;
            store.unread(host, &name, bad)?;
            return Err(yebisu_recall::Error::Invalid("terminals of a host").into());
        }
        open.known.entry((host, id)).or_insert(contents);
        // Another thread may have been faster; there is one of each.
        let clock = open.clock;
        let text = Arc::new(Text::Index(Box::new(file)));
        let (_, text) = open.indexes.entry((host, id)).or_insert((clock, text));
        let text = Arc::clone(text);
        open.close_some();
        Ok(text)
    }

    /// An index file did not read. Damage in it is no reason to believe the rest
    /// of it.
    pub(crate) fn failed(
        &self,
        shared: &Shared,
        store: &Store,
        host: HostId,
        name: &FileName,
        error: &crate::Error,
    ) {
        if let FileName::Index { id } = name
            && shared.unread(store, host, name, error)
        {
            let mut open = lock(&self.open);
            open.indexes.remove(&(host, *id));
            open.known.remove(&(host, *id));
        }
    }

    pub(crate) fn get(&self, shared: &Shared, store: &Store, volume: &Volume) -> Result<Arc<Text>> {
        if let FileName::Index { id } = volume.name {
            return self.index(shared, store, volume.host, id);
        }
        if let Some(text) = lock(&self.open).kept(volume) {
            return Ok(text);
        }
        let _desk = lock(&self.desk);
        // Another thread may just have read this one.
        if let Some(text) = lock(&self.open).kept(volume) {
            return Ok(text);
        }
        let segment = shared.segment(store, volume.host, &volume.name)?;
        learn(store, volume.host, &segment);
        let lines = Lines::of(&segment, volume.follows).numbered(volume.id);
        let text = Arc::new(Text::Lines(lines));
        let mut open = lock(&self.open);
        if !store.holds(volume.host, &volume.name) {
            // Forgotten while it was read: nothing of it may stay.
            return Err(gone());
        }
        let clock = open.clock;
        open.lines.insert(volume.id, (clock, Arc::clone(&text)));
        open.weigh();
        while open.weight > KEPT && open.lines.len() > 1 {
            let oldest = open.lines.iter().min_by_key(|(_, (used, _))| *used);
            let Some(oldest) = oldest.map(|(id, _)| *id) else {
                break;
            };
            open.lines.remove(&oldest);
            open.weigh();
        }
        Ok(text)
    }

    /// Lets go of what is no longer stored, forgotten terminals above all.
    pub(crate) fn tidy(&self, store: &Store) {
        let mut open = lock(&self.open);
        let open = &mut *open;
        let gone: Vec<Key> = {
            let known = open.numbers.keys();
            let gone = known.filter(|(host, name, _)| !store.holds(*host, name));
            gone.cloned().collect()
        };
        let mut had_index = false;
        for key in gone {
            let number = open.numbers.remove(&key);
            number.map(|number| open.lines.remove(&number));
            if let (host, FileName::Index { id }, _) = key {
                open.indexes.remove(&(host, id));
                had_index |= open.known.remove(&(host, id)).is_some();
            }
        }
        if had_index {
            self.blocks.clear();
        }
        open.listed = None;
        open.weigh();
    }

    /// Lets go of everything: the store it is of was deleted.
    pub(crate) fn clear(&self) {
        let mut open = lock(&self.open);
        // Numbers go on, for a search may still know the old ones.
        *open = Open {
            next: open.next,
            most: open.most,
            ..Open::default()
        };
        drop(open);
        self.blocks.clear();
    }

    /// Whether a file can be searched without reading it from the disk first.
    pub(crate) fn has(&self, volume: &Volume) -> bool {
        lock(&self.open).kept(volume).is_some()
    }

    /// The host whose index files have a terminal's text.
    pub(crate) fn host_of(&self, uid: TerminalUid) -> Option<HostId> {
        let open = lock(&self.open);
        let mut known = open.known.iter();
        known
            .find(|(_, contents)| contents.stream(uid).is_some())
            .map(|((host, _), _)| *host)
    }

    /// Whether what is kept of segments has no room for more.
    pub(crate) fn is_full(&self) -> bool {
        lock(&self.open).weight > KEPT / 10 * 9
    }
}

fn gone() -> crate::Error {
    std::io::Error::from(std::io::ErrorKind::NotFound).into()
}

/// Tells the store what a terminal is called if it does not know.
fn learn(store: &Store, host: HostId, segment: &Segment) {
    let uid = segment.head().uid;
    let is_nameless = |shelf: &Shelf| {
        let terminal = shelf.catalog.terminals.get(&uid);
        terminal.is_some_and(|terminal| terminal.card.is_none())
    };
    if store.with(host, is_nameless) != Some(true) {
        return;
    }
    let card = Card::of(segment);
    store.learn(host, |catalog| {
        let terminal = catalog.terminals.get_mut(&uid);
        let Some(terminal) = terminal.filter(|terminal| terminal.card.is_none()) else {
            return false;
        };
        terminal.card = Some(card);
        true
    });
}

/// For tests of what is let go.
#[cfg(test)]
impl Library {
    pub(crate) fn holds_nothing_of(&self, uid: TerminalUid) -> bool {
        let open = lock(&self.open);
        let texts = open.indexes.values().chain(open.lines.values());
        let mut texts = texts.map(|(_, text)| match &**text {
            Text::Index(file) => file.streams().iter().any(|stream| stream.uid == uid),
            Text::Lines(lines) => lines.uid() == uid,
        });
        let is_known = open.known.values().any(|one| one.stream(uid).is_some());
        let mut known = open.numbers.keys();
        let names =
            |(_, name, _): &Key| matches!(name, FileName::Segment { uid: of, .. } if *of == uid);
        !is_known && !texts.any(|holds| holds) && !known.any(names)
    }

    pub(crate) fn bytes_of_blocks(&self) -> usize {
        self.blocks.bytes()
    }

    pub(crate) fn open_at_most(&self, bytes: usize) {
        lock(&self.open).most = bytes;
    }

    /// Bytes of open index files, and of what is known of all.
    pub(crate) fn bytes_of_indexes(&self) -> (usize, usize) {
        let open = lock(&self.open);
        let texts = open.indexes.values().map(|(_, text)| text.weight());
        let known = open.known.values().map(|one| one.weight());
        (texts.sum(), known.sum())
    }
}
