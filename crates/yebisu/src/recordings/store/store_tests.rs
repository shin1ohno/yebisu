use super::*;
use crate::recordings::{
    store::disk::System,
    test_support::{Folder, HOST, Memory, lines, ok, record, some, uid},
};
use yebisu_recall::{segment::digest, sync::FileInfo};

const NOW: Moment = Moment(1_000_000);

fn open(folder: &Folder, vault: &Memory, limit: u64) -> Result<Store, Shut> {
    Store::open(&folder.path().join("r"), vault, Arc::new(System), limit)
}

fn info(name: FileName, bytes: &[u8], to: u64) -> FileInfo {
    FileInfo {
        name,
        len: bytes.len() as u64,
        sha256: digest(bytes),
        from: Moment(0),
        to: Moment(to),
    }
}

fn page(changes: Vec<Change>, next: u64) -> Listed {
    Listed {
        changes,
        next,
        more: false,
        reset: false,
    }
}

/// Lists a file and fetches it whole.
fn put(store: &Store, name: &FileName, bytes: &[u8], to: u64) {
    let next = store.with(HOST, |shelf| shelf.catalog.cursor).flatten();
    let page = page(
        vec![Change::Added(info(name.clone(), bytes, to))],
        next.unwrap_or(0) + 1,
    );
    ok(store.apply(HOST, page, NOW));
    assert!(matches!(fetch(store, name, bytes), Progress::Whole(_)));
}

fn fetch(store: &Store, name: &FileName, bytes: &[u8]) -> Progress {
    let mut download = some(ok(store.fetch(HOST, name)));
    loop {
        let (offset, len) = download.wanted();
        let part = &bytes[offset as usize..offset as usize + len as usize];
        match ok(download.push(part)) {
            Progress::More => {}
            end => return end,
        }
    }
}

fn text(id: u64) -> FileName {
    FileName::Index { id }
}

fn segment(number: u8, index: u32) -> FileName {
    FileName::Segment {
        uid: uid(number),
        index,
    }
}

/// Bytes that do not repeat within a piece.
fn noise(len: usize, seed: u64) -> Vec<u8> {
    let mut state = seed | 1;
    let next = |_| {
        state = state
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        (state >> 56) as u8
    };
    (0..len).map(next).collect()
}

#[test]
fn what_was_stored_reads_back_after_a_restart() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let big = noise(PIECE as usize * 2 + 12_345, 1);
    let small = noise(100, 2);
    {
        let store = ok(open(&folder, &vault, LIMIT));
        ok(store.bind("me@a", HOST));
        put(&store, &text(4), &big, 5);
        put(&store, &segment(1, 0), &small, 5);
    }
    let store = ok(open(&folder, &vault, LIMIT));
    assert_eq!(store.targets().get("me@a"), Some(&HOST));
    assert_eq!(ok(store.read(HOST, &text(4))), big);
    assert_eq!(ok(store.read(HOST, &segment(1, 0))), small);
    assert_eq!(store.stored(), big.len() as u64 + 100);
    let file = ok(store.open_file(HOST, &text(4)));
    let across = PIECE as usize - 10;
    assert_eq!(ok(file.read_at(PIECE - 10, 30)), big[across..across + 30]);
    assert!(file.read_at(big.len() as u64 - 1, 2).is_err());
    assert!(
        ok(store.fetch(HOST, &text(4))).is_none(),
        "nothing left to fetch"
    );
}

#[test]
fn nothing_on_the_disk_is_readable_or_named_after_what_was_shown() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, LIMIT));
    ok(store.bind("me@secret-host", HOST));
    let made = record(HOST, uid(1), Moment(5), 10, 9, &lines("needle", 5));
    put(&store, &segment(1, 0), &made[0].bytes, 5);
    put(&store, &text(1), b"needle in plain text", 5);
    ok(store.save_report(HOST, NOW, b"{\"needle\":1}"));
    for (name, _) in folder.files() {
        let bytes = ok(std::fs::read(folder.path().join(&name)));
        for word in [&b"needle"[..], b"secret-host", b"YRSG"] {
            let found = bytes.windows(word.len()).any(|part| part == word);
            assert!(!found, "{name}");
        }
        assert!(!name.contains("secret"), "{name}");
    }
    assert_eq!(
        ok(store.load_report(HOST)),
        (NOW, b"{\"needle\":1}".to_vec())
    );
}

#[test]
fn a_file_of_other_content_is_not_kept() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, LIMIT));
    let right = noise(PIECE as usize + 9, 3);
    let mut wrong = right.clone();
    wrong[7] ^= 1;
    let change = Change::Added(info(text(1), &right, 1));
    ok(store.apply(HOST, page(vec![change], 1), NOW));
    assert_eq!(fetch(&store, &text(1), &wrong), Progress::Wrong);
    assert_eq!(store.stored(), 0);
    assert!(folder.files().keys().all(|name| !name.contains("/text/")));
    assert_eq!(fetch(&store, &text(1), &right), Progress::Whole(None));
    assert_eq!(ok(store.read(HOST, &text(1))), right);
}

#[test]
fn a_download_goes_on_where_it_was_and_takes_no_other_length() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let bytes = noise(PIECE as usize * 3, 4);
    {
        let store = ok(open(&folder, &vault, LIMIT));
        ok(store.apply(
            HOST,
            page(vec![Change::Added(info(text(1), &bytes, 1))], 1),
            NOW,
        ));
        let mut download = some(ok(store.fetch(HOST, &text(1))));
        assert!(download.push(&[]).is_err());
        assert!(download.push(&vec![0; 300 << 10]).is_err());
        // One piece and a part of the next: the part is lost.
        while download.done() < PIECE + 1000 {
            let (offset, _) = download.wanted();
            // A host may give less than was asked for.
            let part = &bytes[offset as usize..][..70_000.min((PIECE - offset % PIECE) as usize)];
            ok(download.push(part));
        }
    }
    let store = ok(open(&folder, &vault, LIMIT));
    let download = some(ok(store.fetch(HOST, &text(1))));
    assert_eq!(download.wanted().0, PIECE);
    drop(download);
    assert_eq!(fetch(&store, &text(1), &bytes), Progress::Whole(None));
    assert_eq!(ok(store.read(HOST, &text(1))), bytes);
}

#[test]
fn a_file_with_a_lost_piece_is_not_whole_before_it_was_checked_again() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let right = noise(PIECE as usize * 2 + 5, 5);
    put(&ok(open(&folder, &vault, LIMIT)), &text(1), &right, 1);
    let files = folder.files();
    let lost = some(files.keys().find(|name| name.ends_with("/text/1.1")));
    ok(std::fs::remove_file(folder.path().join(lost)));
    {
        let store = ok(open(&folder, &vault, LIMIT));
        assert!(store.read(HOST, &text(1)).is_err());
        let mut download = some(ok(store.fetch(HOST, &text(1))));
        assert_eq!(download.wanted().0, PIECE);
        // Not what was there, and the app ends before the last piece.
        let wrong = vec![0; PIECE as usize];
        assert_eq!(ok(download.push(&wrong)), Progress::More);
    }
    let store = ok(open(&folder, &vault, LIMIT));
    assert!(store.read(HOST, &text(1)).is_err());
    assert_eq!(fetch(&store, &text(1), &right), Progress::Wrong);
    assert_eq!(fetch(&store, &text(1), &right), Progress::Whole(None));
    assert_eq!(ok(store.read(HOST, &text(1))), right);
}

#[test]
fn a_locked_keychain_is_not_a_missing_key() {
    let (folder, vault) = (Folder::new(), Memory::default());
    put(&ok(open(&folder, &vault, LIMIT)), &text(1), b"text", 1);
    let key = lock(&vault.key).clone();

    *lock(&vault.refuses) = Some(Refused::Locked);
    assert!(matches!(open(&folder, &vault, LIMIT), Err(Shut::Locked)));
    *lock(&vault.refuses) = Some(Refused::Failed);
    assert!(matches!(open(&folder, &vault, LIMIT), Err(Shut::Failed(_))));
    *lock(&vault.refuses) = None;

    // Gone, or another one: nothing is made anew over the files.
    let before = folder.files();
    *lock(&vault.key) = None;
    assert!(matches!(open(&folder, &vault, LIMIT), Err(Shut::KeyLost)));
    assert!(lock(&vault.key).is_none());
    *lock(&vault.key) = Some(ok(Key::generate()));
    assert!(matches!(open(&folder, &vault, LIMIT), Err(Shut::KeyLost)));
    assert_eq!(folder.files(), before);

    *lock(&vault.key) = key;
    assert_eq!(
        ok(ok(open(&folder, &vault, LIMIT)).read(HOST, &text(1))),
        b"text"
    );

    ok(Store::wipe(&folder.path().join("r"), &System));
    *lock(&vault.key) = None;
    assert_eq!(ok(open(&folder, &vault, LIMIT)).stored(), 0);
}

#[test]
fn each_damaged_file_costs_itself_alone() {
    let (folder, vault) = (Folder::new(), Memory::default());
    {
        let store = ok(open(&folder, &vault, LIMIT));
        ok(store.bind("me@a", HOST));
        put(&store, &segment(1, 0), b"one", 1);
        put(&store, &segment(1, 1), b"two", 2);
        put(&store, &segment(2, 0), b"three", 3);
        put(&store, &text(1), b"four", 4);
    }
    let damage = |end: &str| {
        let files = folder.files();
        let name = some(files.keys().find(|name| name.ends_with(end)));
        let path = folder.path().join(name);
        let mut bytes = ok(std::fs::read(&path));
        let last = bytes.len() - 1;
        bytes[last] ^= 1;
        ok(std::fs::write(&path, bytes));
    };

    damage(&format!("{}/0.0", uid(1)));
    let store = ok(open(&folder, &vault, LIMIT));
    let error = store.read(HOST, &segment(1, 0)).err();
    assert!(error.as_ref().is_some_and(is_damage));
    ok(store.damaged(HOST, &segment(1, 0)));
    assert_eq!(ok(store.read(HOST, &segment(1, 1))), b"two");
    assert_eq!(
        fetch(&store, &segment(1, 0), b"one"),
        Progress::Whole(Some(b"one".to_vec()))
    );
    assert_eq!(ok(store.read(HOST, &segment(1, 0))), b"one");

    // A key: all of that terminal, and nothing else.
    damage(&format!("{}/key", uid(1)));
    let store = ok(open(&folder, &vault, LIMIT));
    assert!(store.read(HOST, &segment(1, 1)).is_err());
    ok(store.damaged(HOST, &segment(1, 1)));
    assert_eq!(ok(store.read(HOST, &segment(2, 0))), b"three");
    for (index, bytes) in [(0, b"one"), (1, b"two")] {
        fetch(&store, &segment(1, index), bytes);
        assert_eq!(ok(store.read(HOST, &segment(1, index))), bytes);
    }

    // The names of the hosts are asked again; the files stay.
    damage("hosts");
    let store = ok(open(&folder, &vault, LIMIT));
    assert!(store.targets().is_empty());
    assert_eq!(ok(store.read(HOST, &text(1))), b"four");

    // Without the list, nothing can be checked: all is fetched again.
    damage("catalog");
    let store = ok(open(&folder, &vault, LIMIT));
    assert_eq!(store.stored(), 0);
    assert!(folder.files().keys().all(|name| !name.contains('.')));
}

#[test]
fn a_file_cannot_stand_in_for_another() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, LIMIT));
    put(&store, &segment(1, 0), b"one", 1);
    put(&store, &segment(1, 1), b"two", 2);
    let files = folder.files();
    let find = |end: &str| {
        folder
            .path()
            .join(some(files.keys().find(|name| name.ends_with(end))))
    };
    ok(std::fs::copy(find("/1.0"), find("/0.0")));
    assert!(store.read(HOST, &segment(1, 0)).is_err());
}

#[test]
fn forgetting_leaves_nothing_of_a_terminal() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, LIMIT));
    put(&store, &segment(1, 0), b"one", 1);
    put(&store, &segment(2, 0), b"two", 1);
    ok(store.apply(HOST, page(vec![Change::Forgotten(uid(1))], 9), NOW));
    let left = folder.files();
    assert!(left.keys().all(|name| !name.contains(&uid(1).to_string())));
    assert!(left.keys().any(|name| name.contains(&uid(2).to_string())));
    ok(store.forget(HOST, uid(2)));
    assert!(
        folder
            .files()
            .keys()
            .all(|name| !name.contains("terminals"))
    );
    assert_eq!(store.stored(), 0);
}

/// The cursor on the disk never says that something is gone which is not, and the
/// one in memory never runs ahead of it.
#[test]
fn the_cursor_moves_only_after_what_had_to_go() {
    use crate::recordings::test_support::Mortal;
    let root = |folder: &Folder| folder.path().join("r");
    let mut whole = false;
    for dies_at in 0..60 {
        let (folder, vault) = (Folder::new(), Memory::default());
        {
            let store = ok(open(&folder, &vault, LIMIT));
            put(&store, &segment(1, 0), b"one", 1);
            put(&store, &text(1), b"two", 1);
        }
        let disk = Arc::new(Mortal::new(usize::MAX));
        let same = Arc::clone(&disk) as Arc<dyn Disk>;
        let store = ok(Store::open(&root(&folder), &vault, same, LIMIT));
        disk.die_in(dies_at);
        let gone = || {
            let changes = vec![Change::Forgotten(uid(1)), Change::Gone(text(1))];
            store.apply(HOST, page(changes, 7), NOW)
        };
        let first = gone();
        let cursor = || store.with(HOST, |shelf| shelf.catalog.cursor).flatten();
        assert_eq!(
            cursor(),
            Some(if first.is_ok() { 7 } else { 2 }),
            "{dies_at}"
        );
        let path = root(&folder).join(HOST.to_string()).join("catalog");
        let kept = ok(store.unseal(&path, &label(HOST, "catalog")));
        let kept = ok(Catalog::decode(&kept));
        let left = folder.files();
        let left = left
            .keys()
            .any(|name| name.contains(&uid(1).to_string()) || name.contains("/text/"));
        assert!(kept.cursor == Some(2) || !left, "{dies_at}");
        whole |= first.is_ok();
        disk.revive();
        ok(gone());
        assert_eq!(cursor(), Some(7));
    }
    assert!(whole);
}

#[test]
fn a_page_with_something_impossible_in_it_still_deletes_and_does_not_count() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, LIMIT));
    put(&store, &segment(1, 0), b"one", 1);
    let mut bad = info(text(3), b"x", 1);
    bad.len = u64::MAX;
    let changes = vec![Change::Forgotten(uid(1)), Change::Added(bad)];
    assert!(store.apply(HOST, page(changes, 50), NOW).is_err());
    assert!(
        folder
            .files()
            .keys()
            .all(|name| !name.contains(&uid(1).to_string()))
    );
    let cursor = store.with(HOST, |shelf| shelf.catalog.cursor).flatten();
    assert_eq!(cursor, Some(1));
}

#[test]
fn only_hosts_that_are_no_longer_saved_go() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, LIMIT));
    let other = HostId([9; 16]);
    ok(store.bind("me@a", HOST));
    ok(store.bind("me@b", other));
    put(&store, &text(1), b"one", 1);
    let saved = |names: &[&str]| {
        names
            .iter()
            .map(|name| (*name).to_owned())
            .collect::<Vec<_>>()
    };
    ok(store.keep_hosts(&saved(&["me@a", "me@b", "me@new"])));
    assert_eq!(store.ids().len(), 2);
    ok(store.keep_hosts(&saved(&["me@b", "me@new"])));
    assert_eq!(store.ids(), [other]);
    assert!(
        folder
            .files()
            .keys()
            .all(|name| !name.contains(&HOST.to_string()))
    );
    assert_eq!(ok(open(&folder, &vault, LIMIT)).targets().len(), 1);

    // A recorder that no saved host is known to be stays until all are known.
    ok(store.apply(other, page(vec![], 1), NOW));
    drop(store);
    ok(std::fs::write(folder.path().join("r/hosts"), b"damaged"));
    let store = ok(open(&folder, &vault, LIMIT));
    ok(store.bind("me@c", HOST));
    ok(store.keep_hosts(&saved(&["me@b"])));
    assert_eq!(store.ids(), [other]);
    ok(store.bind("me@d", HOST));
    ok(store.keep_hosts(&saved(&["me@d"])));
    assert_eq!(store.ids(), [HOST]);
}

#[test]
fn the_oldest_replay_goes_first_and_then_the_oldest_text() {
    let (folder, vault) = (Folder::new(), Memory::default());
    let store = ok(open(&folder, &vault, 1000));
    for (name, to) in [
        (segment(1, 0), 10),
        (segment(1, 1), 20),
        (segment(2, 0), 30),
        (text(1), 5),
        (text(2), 40),
    ] {
        put(&store, &name, &noise(200, to), to);
    }
    let here = |name: &FileName| store.read(HOST, name).is_ok();
    let room_of = |len, name: &FileName, to, asked, keep: &[TerminalUid]| {
        ok(store.make_room(&Room {
            host: HOST,
            name,
            len,
            to: Moment(to),
            now: NOW,
            asked,
            keep,
        }))
    };
    let room =
        |name: &FileName, to, asked, keep: &[TerminalUid]| room_of(200, name, to, asked, keep);
    // Older than all that is here: nothing goes for it, unless it is asked for.
    assert!(!room(&segment(3, 0), 9, false, &[]));
    assert!(here(&segment(1, 0)));
    assert!(room(&segment(3, 0), 9, true, &[uid(1)]));
    assert!(here(&segment(1, 0)) && here(&segment(1, 1)) && !here(&segment(2, 0)));
    put(&store, &segment(3, 0), &noise(200, 9), 50);
    // Text takes the place of replay, the oldest first.
    assert!(room(&text(3), 60, false, &[]));
    assert!(!here(&segment(1, 0)) && here(&segment(1, 1)));
    put(&store, &text(3), &noise(200, 8), 60);
    assert!(room_of(400, &text(9), 99, false, &[]));
    assert!(here(&text(1)) && !here(&segment(1, 1)) && !here(&segment(3, 0)));
    // No replay left: the oldest text.
    put(&store, &text(4), &noise(200, 7), 70);
    put(&store, &text(5), &noise(200, 6), 80);
    assert!(room(&text(6), 90, false, &[]));
    assert!(!here(&text(1)) && here(&text(2)));
    // What cannot fit at all removes nothing.
    assert!(!room_of(2000, &text(9), 99, false, &[]));
    assert!(here(&text(2)));
}
