use gpui::{TestAppContext, px, size};

fn small_viewport_closes(cx: &mut TestAppContext, core: bool) {
    let (view, cx, wire) = super::support::connected(cx, core);
    cx.simulate_keystrokes("cmd-shift-p");
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_some(),
        "palette did not open"
    );
    cx.simulate_resize(size(px(120.), px(120.)));
    cx.run_until_parked();
    assert!(
        cx.debug_bounds("action-palette").is_none(),
        "unusable viewport left palette mounted"
    );
    cx.update(|window, cx| {
        let state = view.read(cx).palette_qa(window);
        assert_eq!(
            state["open"], false,
            "unusable viewport retained a session: {state}"
        );
    });
    assert!(!wire.observed_contains("palette-only-query"));
}

#[gpui::test]
fn unusable_viewport_retires_session(cx: &mut TestAppContext) {
    small_viewport_closes(cx, false);
    small_viewport_closes(cx, true);
}

#[gpui::test]
fn every_open_session_is_painted_or_retired(cx: &mut TestAppContext) {
    for core in [false, true] {
        for changed_owner in [false, true] {
            let (view, cx, _wire) = super::support::connected(cx, core);
            cx.simulate_keystrokes("cmd-shift-p");
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["open"], true, "{state}");
                assert_eq!(state["session"], state["painted_session"], "{state}");
                assert_eq!(state["field_focused"], true, "{state}");
            });
            view.update(cx, |this, cx| {
                if changed_owner {
                    this.board.selection = this.board.selection.wrapping_add(1);
                } else {
                    this.settings_modal = true;
                }
                cx.notify();
            });
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["open"], false, "orphaned session: {state}");
            });
            assert!(cx.debug_bounds("action-palette").is_none());
        }
    }
}
