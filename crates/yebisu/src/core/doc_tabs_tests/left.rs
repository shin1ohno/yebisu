//! What ended here while a read was on its way.
use super::*;
use std::time::{Duration, Instant};

/// A read of two spaces whose terminals were asked for at `at`. `t8` is in no
/// space.
fn read(at: Instant) -> DocSnapshot {
    let value = include_str!("../../../fixtures/herdr-app/two-spaces.json");
    let value = serde_json::from_str(value).unwrap_or_else(|e| panic!("fixture: {e}"));
    DocSnapshot {
        listed: Listed(at),
        busy: vec!["t2".into(), "t8".into()],
        unlabelled: vec![("t8".into(), "t8".into())],
        ..snapshot(&value, &["t1", "t2", "t8", "t9"])
    }
}

#[test]
fn a_read_asked_for_before_a_close_does_not_bring_it_back() {
    let (mut workspace, mut doc) = (Workspace::default(), DocTabs::default());
    let before = Instant::now();
    doc.take(read(before), &mut workspace);
    assert_eq!(drawn(&workspace).len(), 2);
    assert!(!doc.outdated());
    std::thread::sleep(Duration::from_millis(2));
    for address in ["t2", "t8", "t9"] {
        doc.left(address);
    }
    // It also says that a tab lost `t9`, which would get one of the iPad's own.
    let mut late = read(before);
    late.stranded = vec![vec!["t9".into()]];
    doc.take(late, &mut workspace);
    assert_eq!(drawn(&workspace), [pair("1", &["t1"])]);
    assert!(doc.outdated(), "nothing asks for the next read");
    assert!(!doc.holds("t2"));
    assert!(!doc.is_unplaced("t8") && !doc.holds("t9"));
    // A later read that still has them is right: they run.
    std::thread::sleep(Duration::from_millis(2));
    doc.take(read(Instant::now()), &mut workspace);
    assert_eq!(drawn(&workspace).len(), 2);
    assert!(!doc.outdated());
    assert!(doc.is_unplaced("t8"));
    // And an older one says nothing new about them then.
    doc.take(read(before), &mut workspace);
    assert_eq!(drawn(&workspace).len(), 2);
}
