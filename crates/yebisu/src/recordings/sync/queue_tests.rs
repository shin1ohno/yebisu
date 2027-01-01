use super::*;
use crate::recordings::{
    store::catalog::{Catalog, Item},
    test_support::{some, uid},
};
use yebisu_recall::{
    model::Place,
    report::{Answered, Evidence, Fact, NamedBy, Outcome, Row, Statement},
};

const NOW: Moment = Moment(100 * 3600 * 1000);

fn hour(hour: u64) -> Moment {
    Moment(hour * 3600 * 1000)
}

fn item(from: u64, to: u64, held: bool) -> Item {
    Item {
        len: 10,
        sha256: [0; 32],
        from: hour(from),
        to: hour(to),
        stale: false,
        stored: if held { 10 } else { 0 },
        refused: false,
        newer: false,
        tries: 0,
    }
}

#[allow(clippy::field_reassign_with_default, reason = "the rest is private")]
fn shelf() -> Shelf {
    let mut catalog = Catalog::default();
    for (number, index, from, to) in [
        (1, 0, 10, 11),
        (1, 1, 11, 12),
        (1, 2, 80, 90),
        (1, 3, 90, 99),
        (2, 0, 95, 98),
    ] {
        let terminal = catalog.terminals.entry(uid(number)).or_default();
        terminal.segments.insert(index, item(from, to, false));
    }
    catalog.texts.insert(1, item(0, 50, false));
    catalog.texts.insert(2, item(50, 97, false));
    catalog.texts.insert(3, item(97, 99, true));
    let mut shelf = Shelf::default();
    shelf.catalog = catalog;
    shelf
}

fn segment(number: u8, index: u32) -> FileName {
    FileName::Segment {
        uid: uid(number),
        index,
    }
}

#[test]
fn text_comes_first_then_what_the_report_shows_then_the_night() {
    let place = Place {
        uid: uid(1),
        at: hour(11).plus(5),
        seq: 1,
    };
    let row = Row {
        outcome: Outcome::Failed,
        uid: uid(1),
        task: String::new(),
        named_by: NamedBy::Title,
        terminal: String::new(),
        program: String::new(),
        under: None,
        from: hour(1),
        until: hour(12),
        not_before: None,
        unknown_since: None,
        commits: 0,
        pull_requests: 0,
        facts: vec![Statement {
            fact: Fact::Done,
            evidence: Evidence {
                place,
                quote: String::new(),
                by: Default::default(),
            },
        }],
    };
    let waited = Answered {
        uid: uid(1),
        from: hour(80),
        to: hour(81),
        kind: None,
        said: String::new(),
        evidence: Evidence {
            place: Place {
                uid: uid(1),
                at: hour(81),
                seq: 7,
            },
            quote: String::new(),
            by: Default::default(),
        },
    };
    let mut report = FullReport {
        report: yebisu_recall::report::Report {
            rows: vec![row],
            ..Default::default()
        },
        ..FullReport::default()
    };
    let mut skip = BTreeSet::new();
    let mut files = plan(&shelf(), Some(&report), NOW, &skip);
    files.reverse();
    let index = |id| FileName::Index { id };
    let expected = [
        index(2),
        index(1),
        segment(1, 1),
        segment(1, 3),
        segment(2, 0),
        segment(1, 2),
    ];
    assert_eq!(files, expected);
    // What an answered wait points at is shown, too.
    report.beside.answered = vec![waited];
    let mut files = plan(&shelf(), Some(&report), NOW, &skip);
    files.reverse();
    assert_eq!(files[2..4], [segment(1, 2), segment(1, 1)]);
    skip.insert(index(2));
    assert_eq!(plan(&shelf(), None, NOW, &skip).len(), 4);
}

#[test]
fn an_opened_recording_is_fetched_from_where_somebody_looks() {
    let mut shelf = shelf();
    let mut skip = BTreeSet::new();
    let mut order = Vec::new();
    while let Some(name) = {
        let terminal = some(shelf.catalog.terminals.get(&uid(1)));
        opened(terminal, uid(1), Some(hour(80).plus(9)), &skip)
    } {
        some(shelf.catalog.item_mut(&name)).stored = 10;
        order.push(name);
    }
    let expected = [2, 3, 1, 0].map(|index| segment(1, index));
    assert_eq!(order, expected);
    let terminal = some(shelf.catalog.terminals.get(&uid(2)));
    assert_eq!(opened(terminal, uid(2), None, &skip), Some(segment(2, 0)));
    skip.insert(segment(2, 0));
    assert_eq!(opened(terminal, uid(2), None, &skip), None);
}

#[test]
fn a_merged_file_that_a_kill_left_in_parts_is_not_asked_for() {
    let mut shelf = shelf();
    let name = FileName::Index { id: 2 };
    let queue = |shelf: &Shelf| plan(shelf, None, NOW, &BTreeSet::new());
    assert!(queue(&shelf).contains(&name));
    shelf.catalog.merged.insert(2);
    assert!(!queue(&shelf).contains(&name));
}
