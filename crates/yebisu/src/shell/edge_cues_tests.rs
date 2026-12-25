//! herdr-app #1048: a long line looked clipped until the first scroll.
use super::Edges;
use crate::{app::Smoke, mock_peer, shell::style::metric};
use gpui::{
    Bounds, Entity, Modifiers, Pixels, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext,
    TouchPhase, VisualTestContext, point, px, size,
};
use std::{
    sync::Arc,
    time::{Duration, Instant},
};

/// A terminal in a window `width` wide with tabs of these names.
fn window<'a>(
    cx: &'a mut TestAppContext,
    width: f32,
    names: &[String],
) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(1000.)));
    let (client, _) = mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host("edges");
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
    view.update(cx, |this, cx| {
        let snapshot = this.terminal.live.snapshot.as_mut();
        let snapshot = Arc::make_mut(snapshot.unwrap_or_else(|| panic!("snapshot")));
        let workspace = snapshot.focused_workspace_id.clone();
        let first = snapshot
            .tabs
            .iter()
            .find(|tab| Some(&tab.workspace_id) == workspace.as_ref())
            .cloned()
            .unwrap_or_else(|| panic!("a tab of the focused workspace"));
        snapshot
            .tabs
            .retain(|tab| Some(&tab.workspace_id) != workspace.as_ref());
        for (n, name) in names.iter().enumerate() {
            let mut tab = first.clone();
            if n > 0 {
                tab.tab_id = format!("extra-{n}");
                tab.focused = false;
            }
            tab.custom_label = true;
            tab.label = name.clone();
            snapshot.tabs.push(tab);
        }
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector}"))
}

fn swipe(cx: &mut VisualTestContext, at: gpui::Point<Pixels>, x: f32) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(x), px(0.))),
        modifiers: Modifiers::none(),
        touch_phase: TouchPhase::Started,
        source: ScrollSource::Touch,
    });
    cx.run_until_parked();
}

fn tabs(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Edges {
    view.read_with(cx, |this, _| this.shell.edges.tabs.painted())
}

#[gpui::test]
fn issue_1048_the_tab_row_shows_that_it_goes_on(cx: &mut TestAppContext) {
    let names = (1..=12)
        .map(|n| format!("long-tab-name-{n:02}"))
        .collect::<Vec<_>>();
    let (view, cx) = window(cx, 800., &names);
    let strip = bounds(cx, "shell-tab-strip");
    // Nobody scrolled yet.
    let [left, right] = tabs(&view, cx);
    assert_eq!(left, None, "nothing before the first tab");
    let right = right.unwrap_or_else(|| panic!("no cue for the tabs past the edge"));
    assert_eq!(right.right(), strip.right());
    assert_eq!(right.size, size(px(metric::EDGE_FADE), strip.size.height));

    swipe(cx, strip.center(), -100.);
    assert!(tabs(&view, cx).iter().all(Option::is_some), "in the middle");
    swipe(cx, strip.center(), -10_000.);
    let [left, right] = tabs(&view, cx);
    assert_eq!(left.map(|fade| fade.left()), Some(strip.left()));
    assert_eq!(right, None, "nothing after the last tab");

    // A tap in the fade still reaches the tab under it.
    let at = point(strip.left() + px(4.), strip.center().y);
    cx.simulate_click(at, Modifiers::none());
    view.read_with(cx, |this, _| {
        assert!(this.terminal.navigating.is_some(), "the fade took the tap");
    });
}

#[gpui::test]
fn issue_1048_a_row_that_fits_shows_no_cue(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 800., &["one".into(), "two".into()]);
    assert_eq!(tabs(&view, cx), [None, None]);
}

/// The other rows that scroll sideways, in a narrow window.
#[gpui::test]
fn issue_1048_the_keys_and_the_edit_bar_show_that_they_go_on(cx: &mut TestAppContext) {
    let (view, cx) = window(cx, 340., &["one".into()]);
    view.update(cx, |this, cx| {
        this.handoff.select_mode = true;
        cx.notify();
    });
    cx.run_until_parked();
    let edges = view.read_with(cx, |this, _| this.shell.edges.clone());
    for (name, painted) in [
        ("the keys", edges.keys.painted()),
        ("the edit bar", edges.edit_bar.painted()),
    ] {
        assert_eq!(painted[0], None, "{name}");
        assert!(painted[1].is_some(), "{name} look complete");
    }
}
