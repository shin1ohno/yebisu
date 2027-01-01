use super::*;
use crate::recordings::{
    store::{LIMIT, Listed, PIECE, Progress, disk::System, vault::Vault},
    test_support::{Folder, HOST, Memory, Small, ok, some},
};
use std::sync::{Arc, atomic::Ordering};
use yebisu_recall::{
    segment::digest,
    sync::{Change, FileInfo},
};

const NOW: Moment = Moment(1_000_000);
const OTHER: HostId = HostId([8; 16]);

fn text(id: u64) -> FileName {
    FileName::Index { id }
}

fn listed(name: &FileName, bytes: &[u8], to: Moment) -> Listed {
    let info = FileInfo {
        name: name.clone(),
        len: bytes.len() as u64,
        sha256: digest(bytes),
        from: Moment(0),
        to,
    };
    Listed {
        changes: vec![Change::Added(info)],
        next: 1,
        more: false,
        reset: false,
    }
}

fn push(download: &mut crate::recordings::store::Download<'_>, bytes: &[u8]) -> Progress {
    let (offset, len) = download.wanted();
    let part = &bytes[offset as usize..offset as usize + len as usize];
    ok(download.push(part))
}

/// Fetches a file if there is room for it, as a session does.
fn put(store: &Store, host: HostId, name: &FileName, bytes: &[u8], to: Moment) -> bool {
    ok(store.apply(host, listed(name, bytes, to), NOW));
    if !make(store, host, name, bytes.len(), to) {
        return false;
    }
    let mut download = some(ok(store.fetch(host, name)));
    while push(&mut download, bytes) == Progress::More {}
    store.holds(host, name)
}

fn make(store: &Store, host: HostId, name: &FileName, len: usize, to: Moment) -> bool {
    ok(store.make_room(&Room {
        host,
        name,
        len: len as u64,
        to,
        now: NOW,
        asked: false,
        keep: &[],
    }))
}

fn open(folder: &Folder, limit: u64) -> Store {
    let vault = Memory::default();
    let store = ok(Store::open(
        folder.path(),
        &vault as &dyn Vault,
        Arc::new(System),
        limit,
    ));
    ok(store.bind("a", HOST));
    ok(store.bind("b", OTHER));
    store
}

#[test]
fn a_host_with_dates_ahead_takes_nothing_of_what_another_one_needs() {
    let folder = Folder::new();
    let store = open(&folder, 1000);
    assert!(put(&store, HOST, &text(1), &[1; 300], Moment(10)));
    assert!(put(&store, HOST, &text(2), &[2; 300], NOW));
    // What this one says of its time is far ahead.
    let ahead = |id: u64| Moment(u64::MAX / 2 + id);
    for id in 1..=5 {
        put(&store, OTHER, &text(id), &[3; 300], ahead(id));
    }
    // The other had more than its half, and gave that up.
    assert!(!store.holds(HOST, &text(1)) && store.holds(HOST, &text(2)));
    // Among its own files the newest stay.
    let own: Vec<bool> = (1..=5).map(|id| store.holds(OTHER, &text(id))).collect();
    assert_eq!(own, [false, false, false, true, true]);
    // Both now have less than a half, or as much: nobody takes from the other.
    assert!(!put(&store, OTHER, &text(9), &[9; 800], ahead(9)));
    assert!(store.holds(HOST, &text(2)));
    // What the first one has of today is as new as anything.
    assert!(put(&store, HOST, &text(3), &[4; 300], NOW.plus(5)));
    assert!(store.holds(HOST, &text(3)) && !store.holds(HOST, &text(2)));
}

#[test]
fn a_host_keeps_its_share_however_old_it_is() {
    let folder = Folder::new();
    let store = open(&folder, 1000);
    for id in 1..=2 {
        assert!(put(&store, HOST, &text(id), &[1; 300], Moment(id)));
    }
    for id in 1..=5 {
        put(&store, OTHER, &text(id), &[3; 300], Moment(100 + id));
    }
    // One of two was more than its half.
    let kept: Vec<bool> = (1..=2).map(|id| store.holds(HOST, &text(id))).collect();
    assert_eq!(kept, [false, true]);
}

#[test]
fn a_file_whose_start_was_given_up_is_not_whole() {
    let folder = Folder::new();
    let store = open(&folder, 5 * PIECE);
    let piece = PIECE as usize;
    let bytes = vec![3; piece * 4];
    ok(store.apply(HOST, listed(&text(1), &bytes, Moment(10)), NOW));
    let mut download = some(ok(store.fetch(HOST, &text(1))));
    for _ in 0..3 {
        assert_eq!(push(&mut download, &bytes), Progress::More);
    }
    assert!(download.goes_on());
    // The other worker needs the room for something newer.
    let newer = vec![4; piece * 3];
    ok(store.apply(OTHER, listed(&text(1), &newer, Moment(20)), NOW));
    assert!(make(&store, OTHER, &text(1), newer.len(), Moment(20)));
    assert!(!download.goes_on());
    assert_eq!(push(&mut download, &bytes), Progress::Gone);
    drop(download);
    assert!(!store.holds(HOST, &text(1)));
    assert_eq!(store.stored(), 0);
    assert!(folder.files().keys().all(|name| !name.contains("/text/")));
    // It can come again, whole.
    assert!(put(&store, HOST, &text(1), &bytes, Moment(10)));
    assert_eq!(ok(store.read(HOST, &text(1))), bytes);
}

#[test]
fn an_ipad_without_room_gives_up_the_old_for_the_new() {
    let vault = Memory::default();
    for lies in [0, 10_000_000] {
        let folder = Folder::new();
        let disk = Arc::new(Small::new(100_000));
        disk.lies.store(lies, Ordering::Release);
        let store = ok(Store::open(
            folder.path(),
            &vault,
            Arc::clone(&disk) as Arc<_>,
            LIMIT,
        ));
        // It leaves room for others, if there is as much as the disk says.
        let reserve = if lies == 0 { 30_000 } else { 0 };
        let store = store.reserving(reserve);
        ok(store.bind("a", HOST));
        for id in 1..=20 {
            let bytes = vec![id as u8; 9_000];
            // A disk that says it has room and refuses: once more, as a session
            // does.
            let put = |store: &Store| {
                let name = text(id);
                ok(store.apply(HOST, listed(&name, &bytes, Moment(id)), NOW));
                assert!(make(store, HOST, &name, bytes.len(), Moment(id)));
                let mut download = some(ok(store.fetch(HOST, &name)));
                download.push(&bytes).is_ok()
            };
            let done = put(&store) || (store.was_full() && put(&store));
            assert!(done && store.holds(HOST, &text(id)), "file {id}, {lies}");
        }
        assert!(!store.holds(HOST, &text(1)));
        // Files have a few bytes more than what is in them.
        let left = 100_000 - disk.used() as u64;
        assert!(left + 3_000 >= reserve, "{left} bytes are left");
        assert!(store.stored() >= 50_000);
    }
}

#[test]
fn a_full_ipad_keeps_some_recordings_all_the_same() {
    let folder = Folder::new();
    let disk = Arc::new(Small::new(100_000));
    let vault = Memory::default();
    let store = ok(Store::open(
        folder.path(),
        &vault,
        Arc::clone(&disk) as Arc<_>,
        LIMIT,
    ));
    let store = store.reserving(200_000);
    ok(store.bind("a", HOST));
    // Less is free than others should have; a quarter of that is its own.
    for id in 1..=10 {
        assert!(put(&store, HOST, &text(id), &[id as u8; 9_000], Moment(id)));
    }
    let stored = store.stored();
    assert!((40_000..=50_000).contains(&stored), "{stored}");
    assert!(ok(store.trim()));
    assert_eq!(store.stored(), stored);
}

/// Time on the processor, which the load of the machine does not change.
#[cfg(target_os = "linux")]
fn on_cpu() -> std::time::Duration {
    let text = ok(std::fs::read_to_string("/proc/thread-self/schedstat"));
    let ns = text.split(' ').next().and_then(|ns| ns.parse().ok());
    std::time::Duration::from_nanos(some(ns))
}

#[test]
#[cfg(target_os = "linux")]
fn a_list_of_many_files_is_read_and_thinned_out_in_one_pass() {
    use yebisu_recall::model::TerminalUid;
    const TERMINALS: u32 = 2_000;
    const FILES: u32 = 60_000;
    let folder = Folder::new();
    let store = open(&folder, 9_990_000_000);
    let of = |n: u32| {
        let mut uid = [0; 16];
        uid[..4].copy_from_slice(&(n % TERMINALS).to_be_bytes());
        Change::Added(FileInfo {
            name: FileName::Segment {
                uid: TerminalUid(uid),
                index: n / TERMINALS,
            },
            len: 9_990_000_000 / u64::from(FILES),
            sha256: [1; 32],
            from: Moment(u64::from(n)),
            to: Moment(u64::from(n) + 1),
        })
    };
    let began = on_cpu();
    for page in 0..FILES / 2000 {
        let changes = (page * 2000..page * 2000 + 2000).map(of).collect();
        let page = Listed {
            changes,
            next: u64::from(page) + 1,
            more: true,
            reset: false,
        };
        ok(store.apply(HOST, page, NOW));
    }
    let read = on_cpu() - began;
    store.learn(HOST, |catalog| {
        let terminals = catalog.terminals.values_mut();
        let items = terminals.flat_map(|terminal| terminal.segments.values_mut());
        items.for_each(|item| item.stored = item.len);
        true
    });
    // Counts what is stored.
    ok(store.apply(
        HOST,
        Listed {
            next: 99,
            more: true,
            ..Listed::default()
        },
        NOW,
    ));
    assert!(store.stored() > 9_900_000_000);
    let began = on_cpu();
    assert!(make(&store, HOST, &text(1), 30_000_000, NOW));
    let made = on_cpu() - began;
    println!("list {read:?}, room {made:?}");
    assert!(store.stored() < 9_900_000_000);
    // Without counting all for each one: that took minutes.
    assert!(
        read.as_secs() < 20 && made.as_secs() < 3,
        "{read:?} {made:?}"
    );
    ok(store.forget(HOST, TerminalUid([0; 16])));
}
