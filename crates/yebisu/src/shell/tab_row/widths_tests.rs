use super::{
    super::{pinned_width, tab_appearance},
    *,
};
use crate::app::Smoke;
use gpui::{Entity, TestAppContext, VisualTestContext, px, size};
use std::time::{Duration, Instant};

#[test]
fn tabs_share_the_room_they_have() {
    // All fit: nothing is cut.
    assert!(tab_cap(&[500., 90.], 600.) >= 500.);
    assert!(tab_cap(&[600.], 600.) >= 600.);
    // One is too long: it takes what the others leave.
    assert_eq!(tab_cap(&[2_000., 90.], 600.), 510.);
    // Two are: they share it.
    assert_eq!(tab_cap(&[2_000., 90., 700.], 690.), 300.);
    // No room to share: the strip scrolls instead of crushing names.
    assert_eq!(tab_cap(&[2_000.; 10], 600.), MAX_TAB_WIDTH);
    assert_eq!(tab_cap(&[2_000.], -40.), MAX_TAB_WIDTH);
    assert_eq!(tab_cap(&[], 0.), MAX_TAB_WIDTH);
}

fn show_tabs(view: &Entity<Smoke>, cx: &mut VisualTestContext, names: &[String]) {
    view.update(cx, |this, cx| {
        let snapshot = this.terminal.live.snapshot.as_mut();
        let snapshot = std::sync::Arc::make_mut(snapshot.unwrap_or_else(|| panic!("snapshot")));
        let mut tab = snapshot.tabs[0].clone();
        tab.workspace_id = snapshot.focused_workspace_id.clone().unwrap_or_default();
        tab.custom_label = true;
        snapshot.tabs = names
            .iter()
            .enumerate()
            .map(|(index, name)| {
                tab.tab_id = format!("tab-{index}");
                tab.label.clone_from(name);
                tab.focused = index == 0;
                tab.clone()
            })
            .collect();
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn issue_493_a_long_tab_name_uses_the_rows_free_room(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1180.), px(820.)));
    let (client, _receipts) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host("tab-widths");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        !this.row_tabs().is_empty()
    }) {
        assert!(Instant::now() < deadline, "no tabs");
        std::thread::sleep(Duration::from_millis(5));
    }
    let bounds = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.debug_bounds(selector)
            .unwrap_or_else(|| panic!("{selector} is not drawn"))
    };
    let actions = ["shell-new-tab", "shell-split", "shell-more"];

    // A name of 60 letters alone in the row is whole.
    show_tabs(&view, cx, &["n".repeat(60)]);
    let label = view.read_with(cx, |this, _| this.row_tabs()[0].1.clone());
    let name = cx.update(|window, _| px(text_width(&label, tab_appearance(true).weight, window)));
    assert!(name > px(MAX_TAB_WIDTH), "a name the old limit would cut");
    assert!(bounds(cx, "shell-tab-body-0").size.width >= name);
    let row = bounds(cx, "shell-tab-row");
    let tab = bounds(cx, "shell-tab-0");
    let close = bounds(cx, "shell-tab-close-0");
    assert_eq!(close.size.width, px(CLOSE_WIDTH));
    assert!(close.left() >= tab.left() && close.right() <= tab.right());
    // Its map is drawn before the name.
    let map = MapSpec::MINI.width + metric::INLINE_GAP;
    assert!(tab.size.width <= name + px(TAB_PADDING + map + CLOSE_WIDTH + 17.));
    assert_eq!(bounds(cx, "shell-new-tab").left(), tab.right());

    // One no row holds stops before the actions, its × still inside.
    show_tabs(&view, cx, &["n".repeat(400)]);
    let tab = bounds(cx, "shell-tab-0");
    let close = bounds(cx, "shell-tab-close-0");
    assert!((tab.right() - (row.right() - px(pinned_width()))).abs() <= px(1.));
    assert!(close.right() <= tab.right() && close.size.width == px(CLOSE_WIDTH));

    // Ten of them do not fit: each is cut, and the strip scrolls.
    show_tabs(&view, cx, &vec!["n".repeat(60); 10]);
    for index in ["shell-tab-0", "shell-tab-1", "shell-tab-9"] {
        assert_eq!(bounds(cx, index).size.width, px(MAX_TAB_WIDTH), "{index}");
    }
    for action in actions {
        let action = bounds(cx, action);
        assert!(action.right() <= row.right() && action.left() >= row.left());
    }
}
