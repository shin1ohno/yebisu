//! Issue #1857: a redraw without new data moves nothing in yebisu's own
//! layout. How the system presents the frame needs a device.
use super::*;

#[gpui::test]
fn issue_1857_an_idle_window_draws_the_same_place_twenty_times(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    let step = crate::text_scale::TextScale::from_percent(125).unwrap_or_else(|| panic!("125 %"));
    // herdr-uikit answers the choice with fewer, larger points.
    view.update(cx, |this, _| {
        this.text_scale.chosen = step;
        this.text_scale.platform = step.window_factor();
    });
    cx.simulate_resize(size(px(960.), px(800.)));
    for _ in 0..3 {
        redraw(&view, cx);
    }
    let places = |cx: &mut VisualTestContext| {
        let named = ["shell-tab-row", "shell-tab-0", "terminal-input"].map(|name| bounds(cx, name));
        let grid = view.read_with(cx, |this, _| {
            assert_eq!(this.text_scale.percent_in_force(), 125.);
            this.terminal.geometry.grid
        });
        let quads: Vec<_> = cx.update(|window, _| {
            let quads = window.painted_quads();
            quads.iter().map(|quad| quad.bounds).collect()
        });
        (named, grid, quads)
    };
    let first = places(cx);
    assert!(first.2.len() > 100, "the frame is drawn");
    for round in 0..20 {
        redraw(&view, cx);
        let again = places(cx);
        assert_eq!(again.0, first.0, "round {round}");
        assert_eq!(again.1, first.1, "round {round}");
        assert!(again.2 == first.2, "round {round}: a quad moved");
    }
}
