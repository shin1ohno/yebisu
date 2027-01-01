use super::*;
use crate::store::{
    Plain,
    support::{Bench, Hand, START, ok, uid},
};
use std::{
    fs,
    sync::atomic::{AtomicU64, Ordering},
};

fn info(terminal: u8, index: u32) -> FileInfo {
    FileInfo {
        name: name(terminal, index),
        len: 10,
        sha256: [0; 32],
        from: Moment(1),
        to: Moment(2),
    }
}

fn name(terminal: u8, index: u32) -> FileName {
    FileName::Segment {
        uid: uid(terminal),
        index,
    }
}

/// What an iPad has after it has followed the list to its end.
#[derive(Default)]
struct Pad {
    files: BTreeMap<FileName, FileInfo>,
    cursor: Option<u64>,
    resets: u32,
    pages: u32,
}

impl Pad {
    fn sync(&mut self, listing: &Listing) {
        let mut fresh: Option<BTreeMap<FileName, FileInfo>> = None;
        loop {
            let Tell::Changes {
                changes,
                next,
                more,
                reset,
                ..
            } = listing.after(self.cursor)
            else {
                panic!("another answer");
            };
            assert!(changes.len() <= MAX_CHANGES);
            self.pages += 1;
            assert!(self.pages < 100, "the list has no end");
            if reset {
                self.resets += 1;
                fresh = Some(BTreeMap::new());
            }
            let files = fresh.as_mut().unwrap_or(&mut self.files);
            for change in changes {
                match change {
                    Change::Added(info) => drop(files.insert(info.name.clone(), info)),
                    Change::Gone(name) => drop(files.remove(&name)),
                    Change::Forgotten(of) => files.retain(
                        |name, _| !matches!(name, FileName::Segment { uid, .. } if *uid == of),
                    ),
                }
            }
            self.cursor = Some(next);
            if !more {
                break;
            }
        }
        self.files = fresh.unwrap_or_else(|| std::mem::take(&mut self.files));
    }
}

fn open(path: &Path, clock: &Arc<AtomicU64>) -> Catalog {
    let clock = clock.clone();
    let clock: crate::capture::Clock = Arc::new(move || Moment(clock.load(Ordering::Relaxed)));
    ok(Catalog::open(path.to_owned(), Arc::new(Plain), clock))
}

#[test]
fn a_cursor_goes_on_after_any_restart() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("changes");
    let clock = Arc::new(AtomicU64::new(START));
    let mut catalog = open(&path, &clock);
    let (mut early, mut late) = (Pad::default(), Pad::default());
    let changes = (0..5000).map(|index| Change::Added(info(1, index)));
    catalog.change(changes);
    early.sync(&ok(Listing::read(&path)));
    assert_eq!((early.files.len(), early.pages), (5000, 3));
    drop(catalog);

    let mut catalog = open(&path, &clock);
    catalog.change((0..10).map(|index| Change::Gone(name(1, index))));
    catalog.change([Change::Added(info(2, 0)), Change::Added(info(3, 0))]);
    catalog.change([Change::Forgotten(uid(2))]);
    let listing = ok(Listing::read(&path));
    early.sync(&listing);
    late.sync(&listing);
    assert_eq!(early.files, late.files);
    assert_eq!(early.files.len(), 4991);
    assert_eq!((early.resets, late.resets), (0, 0));
    assert_eq!(early.cursor, late.cursor);
    // Nothing new: the same cursor.
    let Tell::Changes {
        changes,
        next,
        more,
        reset,
        ..
    } = listing.after(early.cursor)
    else {
        panic!("another answer");
    };
    assert_eq!(
        (changes.len(), Some(next), more, reset),
        (0, early.cursor, false, false)
    );
}

#[test]
fn an_unknown_cursor_starts_over() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("changes");
    let mut catalog = open(&path, &Arc::new(AtomicU64::new(START)));
    catalog.change([Change::Added(info(1, 0))]);
    let mut pad = Pad {
        files: [(name(9, 9), info(9, 9))].into(),
        cursor: Some(77),
        ..Pad::default()
    };
    pad.sync(catalog.listing());
    assert_eq!((pad.resets, pad.files.len()), (1, 1));
    assert_eq!(pad.cursor, Some(1));
}

#[test]
fn a_shortened_list_says_the_same() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("changes");
    let clock = Arc::new(AtomicU64::new(START));
    let mut catalog = open(&path, &clock);
    let count = SPARE as u32;
    catalog.change((0..count).map(|index| Change::Added(info(1, index))));
    let (mut old, mut recent) = (Pad::default(), Pad::default());
    old.sync(catalog.listing());
    catalog.change((0..count - 5).map(|index| Change::Gone(name(1, index))));
    recent.sync(catalog.listing());
    clock.fetch_add(REMEMBER + 1, Ordering::Relaxed);
    let last = catalog.listing().next_number();
    let before = ok(fs::metadata(&path)).len();
    ok(catalog.shorten());
    assert!(ok(fs::metadata(&path)).len() < before / 100);
    catalog.change([Change::Added(info(1, count))]);
    let listing = ok(Listing::read(&path));
    assert_eq!(listing.next_number(), last + 1);
    old.sync(&listing);
    recent.sync(&listing);
    // One was away for too long and compares everything.
    assert_eq!((old.resets, recent.resets), (1, 0));
    assert_eq!((old.files.len(), recent.files.len()), (6, 6));
    assert_eq!(old.files, recent.files);
}

/// A list of which old lines were dropped, with 5000 files older than those.
fn thinned(path: &Path) -> Catalog {
    let clock = Arc::new(AtomicU64::new(START));
    let mut catalog = open(path, &clock);
    catalog.change((0..5000).map(|index| Change::Added(info(1, index))));
    let count = SPARE as u32;
    catalog.change((0..count).map(|index| Change::Added(info(2, index))));
    catalog.change((0..count).map(|index| Change::Gone(name(2, index))));
    clock.fetch_add(REMEMBER + 1, Ordering::Relaxed);
    ok(catalog.shorten());
    catalog.change((0..3000).map(|index| Change::Added(info(3, index))));
    catalog
}

#[test]
fn a_new_ipad_reads_a_list_of_old_files_to_its_end() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("changes");
    let mut catalog = thinned(&path);
    assert!(catalog.listing().floor > MAX_CHANGES as u64);
    let mut new = Pad::default();
    new.sync(catalog.listing());
    assert_eq!((new.files.len(), new.resets), (8000, 0));
    // One that was away for too long is told so once.
    let mut old = Pad {
        cursor: Some(1),
        ..Pad::default()
    };
    old.sync(catalog.listing());
    assert_eq!((old.files.len(), old.resets), (8000, 1));
    assert_eq!(old.cursor, new.cursor);

    // A file that goes while the list is read, after it was named.
    let mut slow = Pad::default();
    let Tell::Changes { changes, next, .. } = catalog.listing().after(None) else {
        panic!("another answer");
    };
    for change in changes {
        if let Change::Added(info) = change {
            slow.files.insert(info.name.clone(), info);
        }
    }
    slow.cursor = Some(next);
    catalog.change([Change::Gone(name(1, 0)), Change::Forgotten(uid(3))]);
    let listing = ok(Listing::read(&path));
    slow.sync(&listing);
    assert_eq!((slow.files.len(), slow.resets), (4999, 0));
    // From here on it is like any other.
    new.sync(&listing);
    assert_eq!((slow.cursor, slow.files), (new.cursor, new.files));
    // A cursor that nobody gave is not known.
    let Tell::Changes { reset, .. } = listing.after(Some(BEGUN | (listing.last + 1))) else {
        panic!("another answer");
    };
    assert!(reset);
}

#[test]
fn one_who_starts_over_hears_what_was_forgotten() {
    let folder = ok(tempfile::tempdir());
    let path = folder.path().join("changes");
    let mut catalog = open(&path, &Arc::new(AtomicU64::new(START)));
    catalog.change([Change::Added(info(1, 0)), Change::Added(info(2, 0))]);
    ok(catalog.forget(uid(2)));
    let hears = |cursor| {
        let Tell::Changes { changes, .. } = catalog.listing().after(cursor) else {
            panic!("another answer");
        };
        changes.contains(&Change::Forgotten(uid(2)))
    };
    assert!(hears(Some(77)) && !hears(None));
}

#[test]
fn the_list_is_what_is_on_the_disk() {
    let bench = Bench::new();
    let store = bench.store();
    for terminal in 1..=3 {
        let mut hand = Hand::new(&bench, &store, uid(terminal));
        hand.begin();
        hand.end();
    }
    let mut pad = Pad::default();
    pad.sync(ok(bench.reader().listing()));
    assert_eq!(pad.files.len(), 3);
    let mut reader = bench.reader();
    for (name, info) in &pad.files {
        let bytes = ok(reader.read(name, 0, 1 << 20)).unwrap_or_default();
        assert_eq!(bytes.len() as u64, info.len);
        assert_eq!(yebisu_recall::segment::digest(&bytes), info.sha256);
    }
    ok(store.forget(uid(2)));
    pad.sync(ok(reader.listing()));
    assert_eq!(pad.files.len(), 2);
    assert_eq!(ok(reader.read(&name(2, 0), 0, 10)), None);
}
