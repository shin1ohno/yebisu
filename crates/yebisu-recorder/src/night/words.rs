//! The text of a terminal for the report: what index files have, and what is in
//! none of them yet.

use crate::{
    Error, Result,
    store::{
        Index, TRIES, TextInfo, is_gone,
        reader::{Reader, Recorded},
    },
    text::Rest,
};
use std::{
    collections::HashMap,
    ops::{ControlFlow, RangeInclusive},
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicBool, AtomicUsize, Ordering},
    },
    thread,
};
use yebisu_recall::{
    extract::Line,
    index::Cache,
    model::{Moment, TerminalUid},
};

/// Threads that read text.
const THREADS: usize = 4;
/// Unsealed blocks of index files.
const CACHE: usize = 16 << 20;
/// Bytes of lines that are read before somebody asks for them, of one terminal and
/// of all. What goes beyond it is read again, and then nothing is kept.
const AHEAD: usize = 8 << 20;
const ALL_AHEAD: usize = 64 << 20;

/// The last segment of a terminal that is in a file; see [`Rest::new`].
type Covered = Option<(u32, Option<Moment>)>;

pub(super) struct Words {
    texts: Vec<TextInfo>,
    cache: Arc<Cache>,
    /// Lines that are in no file, and behind which segment they begin.
    ahead: HashMap<TerminalUid, (Covered, Vec<Line>)>,
    /// Nobody waits for the answer any more.
    gone: Arc<AtomicBool>,
}

impl Words {
    pub fn open(reader: &Reader, gone: Arc<AtomicBool>) -> Result<Self> {
        Ok(Self {
            texts: reader.texts()?,
            cache: Cache::new(CACHE),
            ahead: HashMap::new(),
            gone,
        })
    }

    pub fn texts(&self) -> &[TextInfo] {
        &self.texts
    }

    fn covered(&self, uid: TerminalUid) -> Covered {
        let covers = self.texts.iter().flat_map(|info| &info.covers);
        let covers = covers.filter(|cover| cover.uid == uid);
        let covered = covers.filter_map(|cover| Some((cover.segments?.1, cover.until)));
        covered.max_by_key(|(index, _)| *index)
    }

    /// Reads what is in no file, for several terminals at once: of all that the
    /// report reads this takes the most time.
    pub fn read_ahead(
        &mut self,
        wanted: &[&Recorded],
        times: &RangeInclusive<Moment>,
        now: Moment,
    ) {
        let next = AtomicUsize::new(0);
        let all = AtomicUsize::new(0);
        let found = Mutex::new(HashMap::new());
        let work = || {
            while let Some(one) = wanted.get(next.fetch_add(1, Ordering::Relaxed)) {
                let covered = self.covered(one.uid);
                let (mut lines, mut own) = (Vec::new(), 0);
                let full = AtomicBool::new(false);
                let goes_on =
                    || !full.load(Ordering::Relaxed) && !self.gone.load(Ordering::Relaxed);
                let read = Rest::new(one, covered).lines(now, &goes_on, &mut |line| {
                    if times.contains(&line.place.at) && goes_on() {
                        let size = size_of::<Line>() + line.text.len();
                        own += size;
                        let all = all.fetch_add(size, Ordering::Relaxed) + size;
                        full.fetch_or(own > AHEAD || all > ALL_AHEAD, Ordering::Relaxed);
                        lines.push(line);
                    }
                });
                // One that does not read is asked again, and says so then.
                if read.is_ok() && !full.load(Ordering::Relaxed) {
                    let mut found = found.lock().unwrap_or_else(PoisonError::into_inner);
                    found.insert(one.uid, (covered, lines));
                } else {
                    all.fetch_sub(own, Ordering::Relaxed);
                }
            }
        };
        thread::scope(|scope| {
            for _ in 1..THREADS.min(wanted.len()) {
                scope.spawn(work);
            }
            work();
        });
        self.ahead = found.into_inner().unwrap_or_else(PoisonError::into_inner);
    }

    /// Every line of a terminal that began in `times`, in order.
    pub fn each(
        &mut self,
        reader: &Reader,
        recorded: Option<&Recorded>,
        uid: TerminalUid,
        times: &RangeInclusive<Moment>,
        now: Moment,
        each: &mut dyn FnMut(Line),
    ) -> Result<()> {
        let gone = self.gone.clone();
        let goes_on = || !gone.load(Ordering::Relaxed);
        for index in self.files(reader, uid, times)? {
            index.lines(uid, *times.start(), *times.end(), |line| {
                each(line);
                match goes_on() {
                    true => ControlFlow::Continue(()),
                    false => ControlFlow::Break(()),
                }
            })?;
        }
        if !goes_on() {
            return Err(Error::Unwanted);
        }
        let covered = self.covered(uid);
        // The files can have more now than when that was read.
        if let Some((_, lines)) = self.ahead.remove(&uid).filter(|(of, _)| *of == covered) {
            lines.into_iter().for_each(each);
            return Ok(());
        }
        let Some(recorded) = recorded else {
            return Ok(());
        };
        Rest::new(recorded, covered)
            .lines(now, &goes_on, &mut |line| {
                if times.contains(&line.place.at) {
                    each(line);
                }
            })
            .map(drop)
    }

    /// The files with lines of a terminal, open and in the order of its segments.
    /// The recorder puts files together and writes some anew: when one is gone, its
    /// text is in another, and the whole list is another one.
    fn files(
        &mut self,
        reader: &Reader,
        uid: TerminalUid,
        times: &RangeInclusive<Moment>,
    ) -> Result<Vec<Index>> {
        let mut tries = TRIES;
        loop {
            let mut files: Vec<(u32, u64)> = Vec::new();
            for info in &self.texts {
                let own = info.covers.iter().find(|cover| cover.uid == uid);
                let first = own.and_then(|cover| cover.segments).map(|(first, _)| first);
                if info.from <= *times.end() && info.to >= *times.start() {
                    files.extend(first.map(|first| (first, info.id)));
                }
            }
            files.sort_unstable();
            let open = |(_, id): (u32, u64)| Ok(reader.text(id)?.index(&self.cache)?.1);
            match files.into_iter().map(open).collect() {
                Err(error) if is_gone(&error) && tries > 0 => {
                    tries -= 1;
                    self.texts = reader.texts()?;
                }
                files => return files,
            }
        }
    }
}
