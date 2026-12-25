use super::*;

fn item(at: usize) -> GalleryItem {
    GalleryItem {
        key: format!("key {at}"),
        name: format!("name {at}"),
        ..GalleryItem::default()
    }
}

fn sent(total: usize, offset: usize) -> Sent {
    let rows = offset..total.min(offset + PAGE);
    Sent {
        total: total as u32,
        offset: offset as u32,
        items: rows.map(item).collect(),
        stopped: false,
        stale: String::new(),
    }
}

fn offset(ask: Option<GalleryAsk>) -> Option<u32> {
    match ask {
        Some(GalleryAsk::List { offset, .. }) => Some(offset),
        _ => None,
    }
}

/// A shelf of 1,000 rows whose first page is here.
fn shelf() -> Shelf {
    let mut shelf = Shelf::default();
    assert_eq!(offset(shelf.next(1)), Some(0));
    assert!(shelf.put(sent(1_000, 0)));
    shelf
}

#[test]
fn nothing_is_known_before_the_first_answer() {
    let mut shelf = Shelf::default();
    assert_eq!((shelf.rows(), shelf.is_current()), (None, false));
    let ask = shelf.next(7);
    let first = GalleryAsk::List {
        kind: None,
        query: String::new(),
        installed: false,
        offset: 0,
        limit: 50,
    };
    assert_eq!(ask, Some(first));
    assert!(shelf.is_asked(7) && shelf.waits());
    assert_eq!(shelf.next(8), None, "one at a time");
    assert!(shelf.put(sent(0, 0)));
    assert_eq!((shelf.rows(), shelf.is_current()), (Some(0), true));
    assert_eq!(shelf.next(9), None);
}

#[test]
fn only_what_is_on_the_screen_is_asked_for() {
    let mut shelf = shelf();
    assert!(shelf.see(0..8));
    // The page below the screen comes early.
    assert_eq!(offset(shelf.next(2)), Some(50));
    // A fling passes over many pages while the host answers.
    for row in (100..900).step_by(100) {
        shelf.see(row..row + 8);
    }
    shelf.see(895..903);
    shelf.put(sent(1_000, 50));
    assert_eq!(offset(shelf.next(3)), Some(850));
    shelf.put(sent(1_000, 850));
    assert_eq!(offset(shelf.next(4)), Some(900));
    shelf.put(sent(1_000, 900));
    assert_eq!(offset(shelf.next(5)), Some(950));
    shelf.put(sent(1_000, 950));
    assert_eq!(offset(shelf.next(6)), None);
    assert_eq!(shelf.row(902).map(|row| row.key.as_str()), Some("key 902"));
    assert_eq!(shelf.row(500), None);
    assert_eq!(shelf.row(1_000), None);
}

#[test]
fn typing_asks_once_for_all_letters_that_came_meanwhile() {
    let mut shelf = shelf();
    let words = |words: &str| Wanted {
        filter: Filter::Mods,
        words: words.into(),
    };
    assert!(shelf.want(words("h")));
    assert!(!shelf.want(words("h")));
    assert!(shelf.next(2).is_some());
    shelf.want(words("he"));
    shelf.want(words("herdr"));
    assert_eq!(shelf.next(3), None);
    assert!(!shelf.put(sent(3, 0)), "nobody looks for h any more");
    assert_eq!(shelf.rows(), Some(1_000), "the old rows stay until then");
    assert!(!shelf.is_current());
    let ask = GalleryAsk::List {
        kind: Some(GalleryKind::Mod),
        query: "herdr".into(),
        installed: false,
        offset: 0,
        limit: 50,
    };
    assert_eq!(shelf.next(4), Some(ask));
    assert!(shelf.put(sent(2, 0)));
    assert_eq!((shelf.rows(), shelf.is_current()), (Some(2), true));
}

#[test]
fn installed_is_a_question_of_its_own() {
    let mut shelf = Shelf::default();
    shelf.want(Wanted {
        filter: Filter::Installed,
        words: String::new(),
    });
    let asks = matches!(
        shelf.next(1),
        Some(GalleryAsk::List {
            installed: true,
            kind: None,
            ..
        })
    );
    assert!(asks);
}

#[test]
fn a_failure_waits_for_the_person_and_keeps_the_rows() {
    let mut shelf = shelf();
    shelf.see(40..60);
    assert!(shelf.next(2).is_some());
    shelf.fail("no network".into());
    assert_eq!(shelf.failed(), Some("no network"));
    assert_eq!(shelf.next(3), None);
    assert!(shelf.row(3).is_some());
    shelf.retry();
    assert_eq!(offset(shelf.next(4)), Some(0));

    // A failed search is over with the next letter.
    let mut shelf = self::shelf();
    shelf.want(Wanted {
        words: "a".into(),
        ..Wanted::default()
    });
    assert!(shelf.next(2).is_some());
    shelf.want(Wanted {
        words: "ab".into(),
        ..Wanted::default()
    });
    shelf.fail("late".into());
    assert_eq!(shelf.failed(), None);
    assert!(shelf.next(3).is_some());
}

#[test]
fn a_list_of_another_length_is_read_again() {
    let mut shelf = shelf();
    shelf.see(40..60);
    assert_eq!(offset(shelf.next(2)), Some(50));
    assert!(
        !shelf.put(sent(1_001, 50)),
        "the same list, so it stays put"
    );
    assert_eq!(shelf.rows(), Some(1_001));
    assert_eq!(offset(shelf.next(3)), Some(0), "every row may have moved");
    shelf.put(sent(1_001, 0));
    // It got much shorter.
    shelf.see(0..8);
    shelf.changed();
    assert_eq!(offset(shelf.next(4)), Some(0));
    shelf.put(sent(10, 0));
    assert_eq!(shelf.rows(), Some(10));
    assert_eq!(shelf.row(60), None);
    assert_eq!(shelf.next(5), None);
}

/// An answer that was on its way when something changed tells what was before.
#[test]
fn a_change_makes_also_the_answer_on_its_way_old() {
    let mut shelf = shelf();
    shelf.see(0..8);
    shelf.changed();
    assert_eq!(offset(shelf.next(2)), Some(0));
    shelf.changed();
    shelf.put(sent(1_000, 0));
    assert_eq!(offset(shelf.next(3)), Some(0));
    shelf.put(sent(1_000, 0));
    assert_eq!(offset(shelf.next(4)), Some(50));
}

#[test]
fn a_host_cannot_fill_the_memory_or_mix_up_the_rows() {
    let mut shelf = Shelf::default();
    assert!(shelf.next(1).is_some());
    let mut many = sent(500, 0);
    many.items = (0..500).map(item).collect();
    many.total = u32::MAX;
    shelf.put(many);
    assert_eq!(shelf.rows(), Some(MAX_ROWS));
    assert_eq!(
        shelf
            .pages
            .values()
            .map(|page| page.items.len())
            .sum::<usize>(),
        PAGE
    );
    for page in 0..200 {
        shelf.see(page * PAGE..page * PAGE + 8);
        while let Some(at) = offset(shelf.next(2)) {
            shelf.put(Sent {
                total: u32::MAX,
                ..sent(MAX_ROWS, at as usize)
            });
        }
        assert!(shelf.pages.len() <= MAX_PAGES);
        assert!(shelf.row(page * PAGE).is_some(), "{page}");
    }
    // Rows from somewhere else are refused, and it does not ask for ever.
    shelf.see(0..8);
    assert_eq!(offset(shelf.next(3)), Some(0));
    shelf.put(sent(MAX_ROWS, 5_000));
    assert!(shelf.failed().is_some());
    assert_eq!(shelf.next(4), None);
    // A page without rows is an answer as well.
    shelf.retry();
    assert_eq!(offset(shelf.next(5)), Some(0));
    shelf.put(Sent {
        items: Vec::new(),
        total: u32::MAX,
        ..sent(0, 0)
    });
    assert_ne!(offset(shelf.next(6)), Some(0));
}

#[test]
fn an_answer_that_was_lost_is_asked_for_again() {
    let mut shelf = shelf();
    shelf.see(0..8);
    assert_eq!(offset(shelf.next(2)), Some(50));
    shelf.lost();
    assert!(!shelf.waits());
    assert!(!shelf.put(sent(1_000, 50)), "it came too late");
    assert!(shelf.row(3).is_some());
    assert_eq!(offset(shelf.next(3)), Some(0));
}

#[test]
fn one_entry_changes_in_its_row() {
    let mut shelf = shelf();
    let mut changed = item(3);
    changed.installed = true;
    shelf.update(&changed);
    assert_eq!(shelf.row(3), Some(&changed));
    assert_eq!(shelf.find("key 3"), Some(&changed));
    assert_eq!(shelf.row(4), Some(&item(4)));
    assert_eq!(shelf.find("key 999"), None);
}
