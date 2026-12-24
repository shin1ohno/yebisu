//! The key band while the panel is up: none in the normal frame and for the
//! compact pager; back when it closed (issue AC9, AC15).
use super::*;

/// A docked software keyboard: the pager-only band above it (#229).
fn software_keyboard(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        this.shell.fit.insets = Some(gpui::WindowInsets {
            ime: gpui::Edges {
                bottom: px(498.),
                ..gpui::Edges::default()
            },
            ..gpui::WindowInsets::default()
        });
        this.shell.fit.hardware_keyboard_attached = false;
        this.shell.fit.keyboard_placement = crate::shell::key_band::bar::Placement::Docked;
        cx.notify();
    });
    cx.run_until_parked();
}

fn band(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    let view = view.clone();
    cx.update(|window, cx| view.read(cx).frame_layout(window).key_band.is_some())
}

fn pager(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    let view = view.clone();
    cx.update(|window, cx| view.read(cx).pager_available_at(window))
}

#[gpui::test]
fn band_zero_while_open(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 1376.);
    software_keyboard(&view, cx);
    assert!(
        band(&view, cx),
        "fixture: a docked software keyboard has the pager band"
    );
    assert!(cx.debug_bounds("shell-pager-band").is_some());
    opened(&view, cx);
    assert!(!band(&view, cx), "the band was kept while the panel is up");
    assert!(cx.debug_bounds("shell-pager-band").is_none());
    let panel = cx
        .debug_bounds("search-panel")
        .unwrap_or_else(|| panic!("panel"));
    assert!(
        panel.bottom() <= px(1000. - 498.),
        "the keyboard covers the panel: {panel:?}"
    );
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(
        band(&view, cx),
        "the band did not come back after the panel closed"
    );
}

#[gpui::test]
fn compact_pager_band_zero(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 1376.);
    software_keyboard(&view, cx);
    assert!(
        pager(&view, cx),
        "fixture: the band makes the pager available"
    );
    opened(&view, cx);
    assert!(
        !pager(&view, cx),
        "the pager still counts the band while the panel is up"
    );
    tap(cx, "search-cancel");
    assert!(pager(&view, cx));
}
