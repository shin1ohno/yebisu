use super::*;
use crate::recordings::test_support::{ok, some, uid};

fn added(name: FileName, len: u64, sha: u8) -> Change {
    Change::Added(FileInfo {
        name,
        len,
        sha256: [sha; 32],
        from: Moment(10),
        to: Moment(20),
    })
}

fn segment(number: u8, index: u32) -> FileName {
    FileName::Segment {
        uid: uid(number),
        index,
    }
}

fn filled() -> Catalog {
    let mut catalog = Catalog::default();
    let mut leaving = Leaving::default();
    for change in [
        added(segment(1, 0), 100, 1),
        added(segment(1, 1), 200, 2),
        added(segment(2, 0), 300, 3),
        added(FileName::Index { id: 9 }, 400, 4),
        Change::Forgotten(uid(3)),
    ] {
        ok(catalog.change(change, &mut leaving));
    }
    // Merged, and the other one is not here.
    catalog.merged.insert(9);
    catalog.name(uid(4), Card::default());
    catalog.cursor = Some(5);
    catalog.complete_at = Some(Moment(77));
    catalog.wish(uid(1), Action::Forget);
    if let Some(terminal) = catalog.terminals.get_mut(&uid(1)) {
        terminal.card = Some(Card {
            name: "夜の端末".into(),
            address: "a".into(),
            program: "claude".into(),
            origin: Origin::Herdr1,
            paused: true,
            seen: Moment(3),
        });
    }
    catalog
}

#[test]
fn a_catalog_reads_back_and_no_cut_or_changed_one_panics() {
    let catalog = filled();
    let bytes = catalog.encode();
    assert_eq!(ok(Catalog::decode(&bytes)), catalog);
    for end in 0..bytes.len() {
        assert!(Catalog::decode(&bytes[..end]).is_err(), "cut at {end}");
        let mut changed = bytes.clone();
        changed[end] ^= 0xff;
        let _ = Catalog::decode(&changed);
    }
    let mut longer = bytes;
    longer.push(0);
    assert!(Catalog::decode(&longer).is_err());
}

#[test]
fn what_is_gone_or_replaced_leaves_and_what_is_named_again_stays() {
    let mut catalog = filled();
    let mut leaving = Leaving::default();
    if let Some(item) = catalog.item_mut(&segment(1, 0)) {
        item.stored = 100;
    }
    ok(catalog.change(added(segment(1, 0), 100, 1), &mut leaving));
    assert_eq!(leaving, Leaving::default());
    assert!(catalog.item(&segment(1, 0)).is_some_and(Item::held));

    ok(catalog.change(added(segment(1, 0), 100, 8), &mut leaving));
    assert_eq!(leaving.files, [segment(1, 0)]);
    assert!(!catalog.item(&segment(1, 0)).is_some_and(Item::held));

    ok(catalog.change(Change::Gone(segment(2, 0)), &mut leaving));
    assert_eq!(leaving.files.len(), 2);
    assert!(!catalog.terminals.contains_key(&uid(2)));
}

#[test]
fn a_forgotten_terminal_is_never_taken_again() {
    let mut catalog = filled();
    let mut leaving = Leaving::default();
    ok(catalog.change(Change::Forgotten(uid(1)), &mut leaving));
    assert_eq!(leaving.terminals, [uid(1)]);
    ok(catalog.change(added(segment(1, 5), 10, 1), &mut leaving));
    assert!(!catalog.terminals.contains_key(&uid(1)));
    assert!(catalog.wishes.is_empty());
}

#[test]
fn a_list_that_begins_anew_drops_what_it_no_longer_names() {
    let mut catalog = filled();
    let mut leaving = Leaving::default();
    catalog.restart();
    ok(catalog.change(added(segment(1, 1), 200, 2), &mut leaving));
    // A kill in the middle of the list keeps the marks.
    let mut catalog = ok(Catalog::decode(&catalog.encode()));
    catalog.finish(Moment(99), &mut leaving);
    assert_eq!(
        leaving.files,
        [segment(1, 0), segment(2, 0), FileName::Index { id: 9 }]
    );
    assert_eq!(catalog.items().count(), 1);
}

#[test]
fn an_impossible_file_is_refused() {
    let mut catalog = Catalog::default();
    let mut leaving = Leaving::default();
    for change in [
        added(segment(1, 0), 0, 1),
        added(segment(1, 0), MAX_SEGMENT + 1, 1),
        added(FileName::Index { id: 1 }, u64::MAX, 1),
        Change::Added(FileInfo {
            name: segment(1, 0),
            len: 1,
            sha256: [0; 32],
            from: Moment(2),
            to: Moment(1),
        }),
    ] {
        assert!(catalog.change(change, &mut leaving).is_err());
    }
    assert_eq!(catalog, Catalog::default());
}

#[test]
fn a_name_is_one_short_line() {
    assert_eq!(short("a\nb\u{1b}[31m"), "a b [31m");
    assert!(short(&"夜".repeat(1000)).len() <= MAX_NAME);
}

#[test]
fn a_merged_file_stays_until_every_other_is_here_unless_something_is_forgotten() {
    let index = |id| FileName::Index { id };
    let begin = || {
        let mut catalog = Catalog::default();
        let mut leaving = Leaving::default();
        for id in [1, 2] {
            ok(catalog.change(added(index(id), 10, 1), &mut leaving));
        }
        some(catalog.texts.get_mut(&1)).stored = 10;
        for change in [
            added(index(3), 20, 3),
            Change::Gone(index(1)),
            Change::Gone(index(2)),
        ] {
            ok(catalog.change(change, &mut leaving));
        }
        // The second was not here, so there is nothing to keep.
        assert_eq!(leaving.files, [index(2)]);
        (catalog, Leaving::default())
    };
    let ids = |catalog: &Catalog| catalog.texts.keys().copied().collect::<Vec<_>>();
    let (mut catalog, mut leaving) = begin();
    catalog.finish(Moment(1), &mut leaving);
    assert_eq!((ids(&catalog), leaving.files.len()), (vec![1, 3], 0));
    some(catalog.texts.get_mut(&3)).stored = 20;
    catalog.settle(&mut leaving);
    assert_eq!(
        (ids(&catalog), &leaving.files[..]),
        (vec![3], &[index(1)][..])
    );
    assert!(catalog.merged.is_empty());

    // It may have the words of the terminal.
    let (mut catalog, mut leaving) = begin();
    ok(catalog.change(Change::Forgotten(uid(1)), &mut leaving));
    assert_eq!(
        (ids(&catalog), &leaving.files[..]),
        (vec![3], &[index(1)][..])
    );
    // So may one that the list drops only after that.
    some(catalog.texts.get_mut(&3)).stored = 20;
    ok(catalog.change(added(index(4), 5, 4), &mut leaving));
    ok(catalog.change(Change::Gone(index(3)), &mut leaving));
    assert_eq!((ids(&catalog), leaving.files.len()), (vec![4], 2));
    // One that came later has nothing of it.
    some(catalog.texts.get_mut(&4)).stored = 5;
    ok(catalog.change(added(index(5), 5, 5), &mut leaving));
    ok(catalog.change(Change::Gone(index(4)), &mut leaving));
    assert_eq!(ids(&catalog), [4, 5]);
}

#[test]
fn a_name_outlives_the_replay_and_goes_when_the_terminal_is_forgotten() {
    let mut catalog = filled();
    let mut leaving = Leaving::default();
    for index in [0, 1] {
        ok(catalog.change(Change::Gone(segment(1, index)), &mut leaving));
    }
    assert!(!catalog.terminals.contains_key(&uid(1)));
    assert_eq!(some(catalog.card(uid(1))).name, "夜の端末");
    // Recorded again, it has its name.
    ok(catalog.change(added(segment(1, 2), 5, 5), &mut leaving));
    assert_eq!(some(catalog.card(uid(1))).name, "夜の端末");
    assert!(!catalog.named.contains_key(&uid(1)));
    ok(catalog.change(Change::Gone(segment(1, 2)), &mut leaving));
    ok(catalog.change(Change::Forgotten(uid(1)), &mut leaving));
    assert!(catalog.card(uid(1)).is_none());
}

/// Text of a session record is all there is of it here, so its name comes with the list
/// of files. A terminal's own recording knows better.
#[test]
fn the_list_names_what_has_no_segment_here() {
    let mut catalog = filled();
    let called = |number, name: &str, to| Called {
        uid: uid(number),
        origin: Origin::ClaudeRecord,
        name: name.to_owned(),
        address: "0a1b2c".to_owned(),
        program: "/usr/bin/claude".to_owned(),
        cwd: "/home/somebody/lemon-tree/".to_owned(),
        from: Moment(1),
        to: Moment(to),
    };
    catalog.learn(vec![
        called(1, "another name", 900),
        called(2, "", 5),
        called(3, "forgotten", 5),
        called(5, "", 5),
        called(6, "a\nplan", 5),
    ]);
    let name = |catalog: &Catalog, number| catalog.card(uid(number)).map(|card| card.name.clone());
    assert_eq!(name(&catalog, 1).as_deref(), Some("夜の端末"));
    assert_eq!(name(&catalog, 2).as_deref(), Some("lemon-tree"));
    assert_eq!(name(&catalog, 3), None);
    assert_eq!(name(&catalog, 5).as_deref(), Some("lemon-tree"));
    let card = some(catalog.card(uid(6))).clone();
    assert_eq!((&*card.name, &*card.program), ("a plan", "claude"));
    assert_eq!((card.origin, card.seen), (Origin::ClaudeRecord, Moment(5)));
    // A later word counts, an earlier one does not.
    catalog.learn(vec![called(6, "older", 4), called(5, "a title", 9)]);
    assert_eq!(name(&catalog, 6).as_deref(), Some("a plan"));
    assert_eq!(name(&catalog, 5).as_deref(), Some("a title"));
    assert_eq!(ok(Catalog::decode(&catalog.encode())), catalog);
    let mut leaving = Leaving::default();
    ok(catalog.change(Change::Forgotten(uid(5)), &mut leaving));
    assert_eq!(name(&catalog, 5), None);
}
