//! The HOSTS rows keep their layout and gestures once their summary line
//! draws no agent icon, in the regular and the compact sidebar:
//! host row, space rows with dot, name, tab count and summary, and the space
//! row's tap and menu.
use super::{
    agent_menu::{click, control, long_press, menu, middle},
    menu_regression::{close_space_menu, space_entries, space_menu},
};
use crate::{
    board::Target,
    shell::{
        search::tests::{terminal_at, wait},
        sidebar::SPACE_ROW_HEIGHT,
        style::{color, metric, text, weight},
    },
};
use gpui::{
    Bounds, Hsla, Modifiers, MouseButton, Pixels, TestAppContext, TextRun, TouchPhase,
    VisualTestContext, px, rgb,
};

/// What one space row of the Herdr 1 peer draws: its name, its tab count,
/// its summary line and the colour of its status dot.
struct Row {
    id: &'static str,
    name: &'static str,
    tabs: &'static str,
    detail: &'static str,
    dot: u32,
    bold: bool,
}

const ROWS: [Row; 2] = [
    Row {
        id: "w1",
        name: "repo",
        tabs: "1 tab",
        detail: "shell · waiting · main",
        dot: color::RED,
        bold: true,
    },
    Row {
        id: "w2",
        name: "second",
        tabs: "1 tab",
        detail: "shell · waiting · main",
        dot: color::RED,
        bold: false,
    },
];

/// The width `text` takes at `size`, shaped the way the row's text is.
fn text_width(cx: &mut VisualTestContext, text: &str, size: f32, bold: bool) -> Pixels {
    cx.update(|window, _| {
        let mut font = window.text_style().font();
        if bold {
            font.weight = weight::BOLD;
        }
        let run = TextRun {
            len: text.len(),
            font,
            color: Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(text.to_owned().into(), px(size), &[run], None)
            .width
    })
}

fn assert_width(cx: &mut VisualTestContext, selector: String, text: &str, size: f32, bold: bool) {
    let drawn = cx
        .debug_bounds(selector.clone().leak())
        .unwrap_or_else(|| panic!("{selector} is not painted"));
    let expected = text_width(cx, text, size, bold);
    assert!(
        (f32::from(drawn.size.width) - f32::from(expected)).abs() < 1.0,
        "{selector}: {text:?} is {expected:?} wide, the element {:?}",
        drawn.size.width
    );
}

/// The row draws its status dot in `dot`, its name, its tab count and its
/// summary line as text of the width the strings take.
fn assert_row_content(cx: &mut VisualTestContext, row: &Row) {
    let id = row.id;
    let dot = bounds(cx, format!("sidebar-space-A-{id}-dot").leak());
    assert_eq!(dot.size, gpui::size(px(metric::DOT), px(metric::DOT)));
    let painted = cx.update(|window, _| {
        let scale = window.scale_factor();
        let at = dot
            .origin
            .map(|value| window.pixel_snap(value).scale(scale));
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.bounds.origin == at)
            .map(|quad| quad.background)
            .collect::<Vec<_>>()
    });
    assert!(
        painted.contains(&rgb(row.dot).into()),
        "{id}: the dot is not painted in {:#08x}: {painted:?}",
        row.dot
    );
    assert_width(
        cx,
        format!("sidebar-space-name-A-{id}"),
        row.name,
        text::NAME,
        row.bold,
    );
    assert_width(
        cx,
        format!("sidebar-space-A-{id}-tabs"),
        row.tabs,
        text::SMALL,
        false,
    );
    assert_width(
        cx,
        format!("sidebar-space-A-{id}-detail"),
        row.detail,
        text::SECONDARY,
        false,
    );
}

fn bounds(cx: &mut VisualTestContext, selector: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not painted"))
}

/// The panel that lists the hosts: always drawn at 1200 pt, opened from the
/// compact header below the 352 pt breakpoint.
fn open_list(cx: &mut VisualTestContext, compact: bool) {
    if compact {
        let menu = bounds(cx, "shell-compact-menu");
        cx.simulate_click(menu.center(), Modifiers::none());
        cx.run_until_parked();
        assert!(cx.debug_bounds("shell-compact-sidebar").is_some());
    }
}

/// One space row: 56 pt, its summary line at the detail indent below the
/// name line, the name after the indent and the dot, all inside the row.
fn assert_space_row(
    cx: &mut VisualTestContext,
    row: &'static str,
    name: &'static str,
    detail: &'static str,
) {
    let row = bounds(cx, row);
    let name = bounds(cx, name);
    let detail = bounds(cx, detail);
    assert_eq!(row.size.height, px(SPACE_ROW_HEIGHT));
    assert_eq!(
        detail.origin.x - row.origin.x,
        px(metric::SPACE_INDENT + metric::DETAIL_INDENT)
    );
    assert!(name.origin.x > row.origin.x + px(metric::SPACE_INDENT));
    assert!(name.bottom() <= detail.origin.y, "name line above summary");
    assert!(row.origin.y <= name.origin.y && detail.bottom() <= row.bottom());
    assert!(detail.right() <= row.right());
}

fn rows_keep_layout_and_gestures(cx: &mut TestAppContext, width: f32) {
    let compact = width < 352.;
    let (view, _receipts, cx) = terminal_at(cx, "A", width);
    // The peer's focused tab has more than one pane. At 340 pt the column
    // shows one, so the first frame sends the automatic Zoom, and
    // `navigating` holds that command until the peer's answer is read. Wait
    // for it, so the gestures below start with no navigation pending.
    wait(
        &view,
        cx,
        "the peer did not answer the automatic Zoom",
        |this| this.terminal.navigating.is_none(),
    );
    open_list(cx, compact);
    let host = bounds(cx, "sidebar-host-A");
    let w1 = bounds(cx, "sidebar-space-A-w1");
    let w2 = bounds(cx, "sidebar-space-A-w2");
    assert!(host.origin.y < w1.origin.y && w1.origin.y < w2.origin.y);
    assert_space_row(
        cx,
        "sidebar-space-A-w1",
        "sidebar-space-name-A-w1",
        "sidebar-space-A-w1-detail",
    );
    assert_space_row(
        cx,
        "sidebar-space-A-w2",
        "sidebar-space-name-A-w2",
        "sidebar-space-A-w2-detail",
    );

    for row in &ROWS {
        assert_row_content(cx, row);
    }

    // The row's menu opens by a long press, a secondary click and a
    // Control-click, with the same items each time.
    let at = middle(cx, "sidebar-space-A-w2");
    long_press(cx, at, TouchPhase::Started);
    assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"), "long press");
    let before = space_entries(&view, cx);
    close_space_menu(&view, cx);
    click(cx, at, MouseButton::Right, Modifiers::none());
    assert_eq!(space_menu(&view, cx).as_deref(), Some("w2"), "secondary");
    assert_eq!(space_entries(&view, cx), before, "secondary");
    close_space_menu(&view, cx);
    click(cx, at, MouseButton::Left, control());
    assert_eq!(
        space_menu(&view, cx).as_deref(),
        Some("w2"),
        "Control-click"
    );
    assert_eq!(space_entries(&view, cx), before, "Control-click");
    assert!(menu(&view, cx).is_null(), "Control-click: no agent menu");
    close_space_menu(&view, cx);
    view.read_with(cx, |this, _| assert!(this.terminal.navigating.is_none()));

    // A tap moves to the row.
    click(cx, at, MouseButton::Left, Modifiers::none());
    view.read_with(cx, |this, _| {
        let target = this.terminal.navigating.as_ref().map(|n| &n.target);
        assert_eq!(
            target,
            Some(&Target::Space("w2".into())),
            "a tap moves to w2"
        );
    });
}

#[gpui::test]
fn hosts_rows_keep_layout_and_gestures_in_the_regular_sidebar(cx: &mut TestAppContext) {
    rows_keep_layout_and_gestures(cx, 1200.);
}

#[gpui::test]
fn hosts_rows_keep_layout_and_gestures_in_the_compact_sidebar(cx: &mut TestAppContext) {
    rows_keep_layout_and_gestures(cx, 340.);
}

/// A name that starts with an emoji is drawn once, right after the dot: no
/// letter tile stands before it.
#[gpui::test]
fn issue_1371_a_space_name_with_an_emoji_has_no_tile_before_it(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 1200.);
    view.update(cx, |this, cx| {
        let live = &mut this.terminal.live;
        let mut snapshot = live.snapshot.as_deref().cloned();
        if let Some(snapshot) = &mut snapshot {
            snapshot.workspaces[1].label = "🚀 api".into();
        }
        live.snapshot = snapshot.map(std::sync::Arc::new);
        cx.notify();
    });
    cx.run_until_parked();
    let dot = bounds(cx, "sidebar-space-A-w2-dot");
    let name = bounds(cx, "sidebar-space-name-A-w2");
    assert_eq!(name.origin.x - dot.right(), px(metric::INLINE_GAP));
    assert_eq!(dot.size.width, px(metric::DOT));
    let width = |cx: &mut VisualTestContext, text: &str| text_width(cx, text, text::NAME, false);
    assert!(
        width(cx, "🚀 api") > width(cx, "api"),
        "the emoji has a width"
    );
    assert_width(
        cx,
        "sidebar-space-name-A-w2".into(),
        "🚀 api",
        text::NAME,
        false,
    );
}
