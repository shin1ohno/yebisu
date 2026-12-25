use super::*;
use crate::recordings::{store::catalog::Item, test_support::uid};

const HOUR: u64 = 3600 * 1000;

fn item(from: u64, to: u64, stored: u64) -> Item {
    Item {
        len: 10,
        sha256: [0; 32],
        from: Moment(from * HOUR),
        to: Moment(to * HOUR),
        stale: false,
        refused: false,
        stored,
        newer: false,
        tries: 0,
    }
}

#[test]
fn what_the_search_lacks_is_text_that_nothing_here_has() {
    let mut catalog = Catalog::default();
    assert_eq!(absent(&catalog), Absent::default());
    catalog.texts.insert(1, item(0, 50, 10));
    catalog.texts.insert(2, item(50, 90, 4));
    // Merged into one of the others: the host has it no longer.
    catalog.texts.insert(3, item(0, 9, 4));
    catalog.merged.insert(3);
    let mut add = |index, item| {
        let terminal = catalog.terminals.entry(uid(1)).or_default();
        terminal.segments.insert(index, item);
    };
    // Its text is in an index file, whether that is here or not.
    add(0, item(10, 11, 0));
    add(1, item(88, 90, 0));
    assert_eq!(
        absent(&catalog),
        Absent {
            bytes: 6,
            ..Absent::default()
        }
    );
    // Newer than all of them.
    let mut add = |index, item| {
        let terminal = catalog.terminals.entry(uid(1)).or_default();
        terminal.segments.insert(index, item);
    };
    add(2, item(90, 91, 3));
    add(3, item(91, 92, 10));
    assert_eq!(absent(&catalog).bytes, 6 + 7);
    if let Some(text) = catalog.texts.get_mut(&2) {
        text.refused = true;
    }
    if let Some(text) = catalog.texts.get_mut(&1) {
        text.newer = true;
    }
    let expected = Absent {
        bytes: 7,
        unread: 1,
        newer: 1,
    };
    assert_eq!(absent(&catalog), expected);
}
