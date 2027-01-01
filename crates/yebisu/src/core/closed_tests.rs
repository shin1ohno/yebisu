use super::*;

fn closed(core: &str, tab: &str) -> Closed {
    Closed {
        core: core.into(),
        space: None,
        tab: tab.into(),
        name: String::new(),
        index: 0,
        layout: Saved::default(),
        panes: Vec::new(),
    }
}

fn next(place: (&str, &str)) -> Option<String> {
    take(place).map(|closed| closed.tab)
}

/// The newest come back first, no more than the bound, each on its own host
/// and session.
#[test]
fn issue_1243_what_closed_is_bounded_and_kept_apart_by_host() {
    let here = ("closed-bound", "default");
    for tab in 0..MOST + 5 {
        keep(here, closed("one", &tab.to_string()));
    }
    for other in [("closed-other", "default"), ("closed-bound", "work")] {
        assert!(!any(other.0, other.1));
        assert_eq!(next(other), None);
    }
    let back = std::iter::from_fn(|| next(here)).collect::<Vec<_>>();
    let expected = (5..MOST + 5).rev().map(|tab| tab.to_string());
    assert_eq!(back, expected.collect::<Vec<_>>());
    assert!(!any(here.0, here.1));
}

/// A core whose state was wiped gives the old addresses to other terminals.
#[test]
fn issue_1243_nothing_that_closed_on_another_core_comes_back() {
    let here = ("closed-core", "default");
    keep(here, closed("old", "a"));
    keep(here, closed("new", "b"));
    serve(here, "new");
    assert_eq!((next(here).as_deref(), next(here)), (Some("b"), None));
}
