//! What the field and the controls do to the filter, and what each way to
//! close leaves of it (issue AC5 to AC8, AC10, AC11).
use super::*;
use crate::shell::search::{HINT, results};

fn titles(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Vec<String> {
    view.update(cx, |this, _| {
        let query = this.sidebar_filter().to_owned();
        let shown = results::build(this, &query);
        shown
            .sections
            .into_iter()
            .flat_map(|section| section.items)
            .map(|item| item.title)
            .collect()
    })
}

/// Typing in the field sets the sidebar filter and narrows the list behind
/// and the rows of the panel with every letter.
#[gpui::test]
fn query_sets_filter_and_sidebar(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx);
    assert!(
        cx.debug_bounds("sidebar-space-A-w2").is_some()
            && cx.debug_bounds("search-row-second").is_some(),
        "fixture: space second is listed"
    );
    for (letter, so_far) in [("r", "r"), ("e", "re"), ("p", "rep"), ("o", "repo")] {
        cx.simulate_input(letter);
        cx.run_until_parked();
        assert_eq!(filter(&view, cx), so_far);
    }
    assert!(cx.debug_bounds("sidebar-space-A-w1").is_some());
    assert!(
        cx.debug_bounds("sidebar-space-A-w2").is_none(),
        "the sidebar did not narrow"
    );
    assert!(cx.debug_bounds("search-row-repo").is_some());
    assert!(cx.debug_bounds("search-row-second").is_none());
    let titles = titles(&view, cx);
    assert!(titles.contains(&"repo".into()) && !titles.contains(&"second".into()));
}

/// Return closes the panel and keeps the filter; the next key reaches the
/// terminal once, and the Return itself never does.
#[gpui::test]
fn return_keeps_filter_next_key_once(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "repo");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!is_open(&view, cx), "Return left the panel open");
    assert_eq!(filter(&view, cx), "repo");
    typed_once(&view, &receipts, cx, "w1:p1", "x");
}

/// Escape closes the panel and clears the filter. One that ends a
/// composition is the input source's and does neither.
#[gpui::test]
fn escape_clears_filter(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "repo");
    mark_text(&view, cx, "に");
    cx.simulate_keystrokes("escape");
    mark_text(&view, cx, "");
    assert!(is_open(&view, cx), "the composition's Escape closed it");
    assert_eq!(filter(&view, cx), "repo");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!is_open(&view, cx));
    assert_eq!(filter(&view, cx), "", "Escape kept the filter");
    typed_once(&view, &receipts, cx, "w1:p1", "x");
}

/// Cancel and a tap beside the panel keep the filter, and the tap does
/// nothing else.
#[gpui::test]
fn user_dismissals_keep_filter(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    for outside in [false, true] {
        view.update(cx, |this, _| this.clear_sidebar_filter());
        opened(&view, cx);
        type_text(&view, cx, "repo");
        if outside {
            let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
            let at = point(grid.right() - px(30.), grid.center().y);
            cx.simulate_click(at, Modifiers::none());
            cx.run_until_parked();
        } else {
            tap(cx, "search-cancel");
        }
        assert!(!is_open(&view, cx), "outside={outside}: still open");
        assert_eq!(filter(&view, cx), "repo", "outside={outside}");
        assert!(
            view.read_with(cx, |this, _| this.handoff.selection.is_none()),
            "the tap reached the terminal"
        );
        typed_once(&view, &receipts, cx, "w1:p1", "x");
    }
}

/// A word still being composed does not narrow the list; closing the panel
/// takes it as it is.
#[gpui::test]
fn a_composition_counts_when_it_is_over(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "re");
    mark_text(&view, cx, "po");
    assert_eq!(filter(&view, cx), "re");
    tap(cx, "search-cancel");
    assert_eq!(filter(&view, cx), "repo");
}

/// "Clear filter" in the empty state empties the filter, the field and the
/// results together, and typing goes on in the field. So does the field's ×.
#[gpui::test]
fn clear_requested_empties_field(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    for clear in ["search-clear", "search-field-clear"] {
        view.update(cx, |this, _| this.clear_sidebar_filter());
        opened(&view, cx);
        type_text(&view, cx, "no-such-space");
        tap(cx, clear);
        assert_eq!(filter(&view, cx), "", "{clear}");
        view.update(cx, |this, _| {
            assert_eq!(this.field_text(field::SEARCH), Some(""), "{clear}");
            let shown = results::build(this, "");
            assert!(shown.empty.is_none(), "the results were not rebuilt");
            assert_eq!(shown.status, HINT);
        });
        type_text(&view, cx, "sec");
        assert_eq!(filter(&view, cx), "sec", "{clear}: the cursor was lost");
        tap(cx, "search-cancel");
    }
}
