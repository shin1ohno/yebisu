//! Rule: Cancel ends the selection.
use super::support::{selection, window};

#[gpui::test]
fn cancel_ends_select_mode_and_the_selection(cx: &mut gpui::TestAppContext) {
    for with_select_mode in [true, false] {
        let (view, cx) = window(cx);
        view.update(cx, |this, _| {
            this.handoff.select_mode = with_select_mode;
            this.handoff.selection = Some(selection());
            assert!(this.is_selecting());
        });
        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.cancel_selection(window, cx));
        });
        view.update(cx, |this, _| {
            assert!(!this.is_selecting(), "select_mode {with_select_mode}");
            assert!(!this.handoff.select_mode);
            assert!(this.handoff.selection.is_none());
        });
    }
}

/// The state half, observed before any render: a render drops a selection
/// whose frame is gone, which would hide a Cancel that forgot to clear it.
#[gpui::test]
fn cancel_clears_the_selection_itself(cx: &mut gpui::TestAppContext) {
    let (view, cx) = window(cx);
    view.update(cx, |this, _| {
        this.handoff.selection = Some(selection());
        assert!(this.is_selecting());
        this.end_selection();
        assert!(this.handoff.selection.is_none());
        assert!(!this.is_selecting());
    });
}
