//! Search results: sections, status and the empty state.
use super::*;
use gpui::{AppContext, TestAppContext};

#[gpui::test]
fn build_says_what_to_type_or_that_nothing_matches(cx: &mut TestAppContext) {
    let view = cx.new(Smoke::new);
    view.update(cx, |this, _| {
        let shown = build(this, "");
        assert_eq!(shown.status, HINT, "a blank query shows the hint");
        assert!(
            shown.empty.is_none(),
            "a blank query is not an empty result"
        );
        let none = build(this, "no-such-space");
        assert!(none.sections.is_empty());
        let empty = none.empty.unwrap_or_else(|| panic!("no empty state"));
        assert_eq!(empty.message, "No matches for “no-such-space”");
        assert_eq!(empty.clear_label, "Clear filter");
        assert_eq!(none.status, "0 spaces · 0 agents");
    });
}

#[test]
fn counts_are_singular_or_plural() {
    assert_eq!(plural(0, "space", "spaces"), "0 spaces");
    assert_eq!(plural(1, "space", "spaces"), "1 space");
    assert_eq!(plural(3, "agent", "agents"), "3 agents");
}
