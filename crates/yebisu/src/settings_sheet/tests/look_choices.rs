//! The look settings pressed as a person presses them: applied at once, saved,
//! and shown again after a restart.
use crate::{
    app::Smoke,
    layout::SidebarSide,
    settings::{
        SettingsHost,
        look::{Corners, InterfaceText},
    },
    settings_pages::Page,
    shell::{
        sidebar::{HOST_ROW_HEIGHT, SPACE_ROW_HEIGHT},
        style::{color, radius, text},
    },
};
use gpui::{
    Bounds, Entity, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
    rgb, size,
};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

fn open<'a>(cx: &'a mut TestAppContext, root: &Path) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let host = SettingsHost::open(root.to_path_buf()).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = Some(host);
            this.begin_settings_modal(window, cx);
        });
    });
    saved(&view, cx);
    (view, cx)
}

fn saved(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        cx.notify();
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < until, "settings did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"))
}

/// Scrolls to the control when it is below or above the visible page, then taps it.
fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let panel = bounds(cx, "settings-panel");
    let header = bounds(cx, "settings-header");
    let control = bounds(cx, selector);
    if control.top() < header.bottom() || control.bottom() > panel.bottom() {
        cx.simulate_event(ScrollEvent {
            position: panel.center(),
            delta: ScrollDelta::Pixels(point(px(0.), panel.center().y - control.center().y)),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    let center = bounds(cx, selector).center();
    assert!(
        center.y > header.bottom() && center.y < panel.bottom(),
        "{selector} cannot be scrolled into sight"
    );
    cx.simulate_click(center, Default::default());
    cx.run_until_parked();
}

fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext, page: Page) {
    view.update(cx, |this, cx| {
        this.settings_page = page;
        cx.notify();
    });
    cx.run_until_parked();
}

/// The drawn panel's corner is `points` round.
#[track_caller]
fn assert_corner(cx: &mut VisualTestContext, points: f32) {
    let panel = bounds(cx, "settings-panel");
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let snap = |at: gpui::Point<Pixels>| at.map(|value| window.pixel_snap(value).scale(scale));
        let panel = Bounds::from_corners(snap(panel.origin), snap(panel.bottom_right()));
        let surface = rgb(color::SURFACE).into();
        let quads = window.painted_quads();
        let drawn = quads
            .iter()
            .find(|quad| quad.bounds == panel && quad.background == surface)
            .unwrap_or_else(|| panic!("the panel is not drawn"));
        assert_eq!(drawn.corner_radii.top_left, px(points).scale(scale));
    });
}

#[gpui::test]
fn look_choices_apply_at_once_and_survive_a_restart(cx: &mut TestAppContext) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("look-choices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (view, cx) = open(cx, &root);
    assert_corner(cx, radius::SHEET);
    let title = bounds(cx, "settings-title").size.height;

    // issue 684
    press(cx, "settings-corners-slight");
    assert_corner(cx, radius::SHEET / 2.);
    press(cx, "settings-corners-square");
    assert_corner(cx, 0.);

    // issue 882: 13 to 18 in five steps, and no further.
    let row = |cx: &mut VisualTestContext, base| {
        view.read_with(cx, |this, _| this.shell.sidebar.sidebar_row_height(base))
    };
    assert_eq!(row(cx, HOST_ROW_HEIGHT), HOST_ROW_HEIGHT);
    for _ in 0..7 {
        press(cx, "settings-interface-larger");
    }
    let largest = InterfaceText::from_points(18.);
    assert_eq!(
        view.read_with(cx, |this, _| Some(this.look.interface_text)),
        largest
    );
    assert!(bounds(cx, "settings-title").size.height > title * 1.3);
    let grown = row(cx, SPACE_ROW_HEIGHT) / SPACE_ROW_HEIGHT;
    assert!((grown - 18. / 13.).abs() < 0.001, "{grown}");

    // issue 1731
    show(&view, cx, Page::Sidebar);
    press(cx, "settings-sidebar-right");
    let sides = view.read_with(cx, |this, _| this.look.sidebar_side);
    assert_eq!(sides, SidebarSide::Right);
    saved(&view, cx);

    let look = view.read_with(cx, |this, _| this.look.clone());
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        this.look = Default::default();
        this.settings = Some(host);
    });
    // The first poll carries the defaults a fresh launch shows.
    saved(&view, cx);
    view.read_with(cx, |this, _| {
        assert_eq!(this.look, look);
        assert_eq!(this.look.corners, Corners::SQUARE);
    });

    press(cx, "settings-sidebar-left");
    show(&view, cx, Page::Fonts);
    press(cx, "settings-corners-round");
    assert_corner(cx, radius::SHEET);
    drop(view);
    let _ = std::fs::remove_dir_all(root);
}

#[gpui::test]
fn review_10764749991_settings_lists_every_gesture(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    cx.run_until_parked();
    press(cx, "settings-page-keyboard");
    let panel = bounds(cx, "settings-panel");
    let mut below = panel.top();
    for index in 0..crate::settings_pages::gestures::GESTURES.len() {
        let id: &'static str = format!("settings-gesture-{index}").leak();
        let row = bounds(cx, id);
        assert!(row.top() >= below, "row {index} overlaps");
        // Two lines of text: what to do, and what happens.
        let line = px(text::BASE * std::f32::consts::GOLDEN_RATIO);
        assert!(row.size.height >= line * 2., "row {index} lacks a text");
        assert!(row.left() >= panel.left() && row.right() <= panel.right());
        below = row.bottom();
    }
}

/// The page is opened for the keys: they stand first, as before the page had
/// choices and the list of gestures.
#[gpui::test]
fn start_8_the_keys_are_the_first_of_the_shortcuts_page(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    cx.run_until_parked();
    press(cx, "settings-page-keyboard");
    let panel = bounds(cx, "settings-panel");
    let keys = bounds(cx, "settings-keys");
    let first = crate::settings_pages::choices::SHORTCUTS[0].id();
    let choice = bounds(cx, format!("settings-{first}-0").leak());
    let gesture = bounds(cx, "settings-gesture-0");
    assert!(keys.top() >= panel.top() && keys.top() < panel.center().y);
    assert!(keys.bottom() <= choice.top(), "{keys:?} {choice:?}");
    assert!(choice.bottom() <= gesture.top(), "{choice:?} {gesture:?}");
}
