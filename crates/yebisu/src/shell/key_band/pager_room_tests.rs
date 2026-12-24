#![cfg(any())] // PORTING: not adapted to the input port yet
//! #265: the pager band above a docked software keyboard gives way when it
//! is what leaves the terminal below its minimum (owner decision
//! 2026-11-27), and every other layout keeps the band and the terminal it had.
//! #283: the band is there only with two or more panes in the focused tab;
//! with one the terminal keeps its 52 pt (owner decision 2026-11-29).
use super::{
    PAGER_HEIGHT, bar,
    tests::{ROW_INSET, install, set_insets, wait_for_terminal},
};
use crate::{
    app::Smoke,
    layout::{Rect, Size, TERMINAL_MIN_HEIGHT},
    mock_peer,
};
use gpui::{Edges, TestAppContext, WindowInsets, px, size};
use sheprd_client::protocol::ClientShellSnapshot;
use std::sync::Arc;

/// The endpoint fixture (one pane, `w1:p1`, in the focused tab) with
/// `count` panes in that tab: the extra ones copy the first, unfocused, as
/// the mock peer's `w1:p3` does.
fn panes(app: &mut Smoke, count: usize) {
    let mut snapshot: ClientShellSnapshot = serde_json::from_str(mock_peer::SNAPSHOT)
        .unwrap_or_else(|error| panic!("endpoint fixture: {error}"));
    let first = snapshot.panes[0].clone();
    for n in 1..count {
        let mut pane = first.clone();
        pane.pane_id = format!("w1:p{}", n + 2);
        pane.focused = false;
        snapshot.panes.push(pane);
    }
    app.terminal.live.snapshot = Some(Arc::new(snapshot));
}

/// The frame's height outside the terminal: tab row 36, its rule, the
/// status bar 44 and its rule.
const CHROME: f32 = 82.;

#[derive(Clone, Copy, Debug)]
enum Keyboard {
    /// A docked software keyboard this tall, its shortcuts bar included.
    Docked(f32),
    /// A hardware keyboard: only the shortcuts bar, docked, this tall.
    Hardware(f32),
    Floating,
    /// No keyboard at all, as on a Mac.
    None,
}

fn insets(bottom: f32) -> WindowInsets {
    WindowInsets {
        ime: Edges {
            bottom: px(bottom),
            ..Edges::default()
        },
        ..WindowInsets::default()
    }
}

/// `layout_for` (the body of `frame_layout`) with `keyboard` up in a full
/// screen window of `width` × `height`: the key band's rectangle and the
/// terminal's height, `None` for Window too small.
fn layout(
    app: &mut Smoke,
    width: f32,
    height: f32,
    keyboard: Keyboard,
) -> (Option<Rect>, Option<f32>) {
    let (bottom, hardware, placement) = match keyboard {
        Keyboard::Docked(inset) => (inset, false, bar::Placement::Docked),
        Keyboard::Hardware(inset) => (inset, true, bar::Placement::Docked),
        // The accessory row at the screen's bottom takes its height.
        Keyboard::Floating => (ROW_INSET, false, bar::Placement::Floating),
        Keyboard::None => (0., false, bar::Placement::Hidden),
    };
    app.shell.fit.hardware_keyboard_attached = hardware;
    app.shell.fit.keyboard_placement = placement;
    let layout = app.layout_for(
        Size::new(width, height),
        &insets(bottom),
        Default::default(),
        false,
    );
    (
        layout.key_band,
        layout.terminal.rect().map(|rect| rect.height),
    )
}

/// (case, width, height, keyboard, band, terminal height).
type Case = (&'static str, f32, f32, Keyboard, Option<Rect>, Option<f32>);

fn pager(width: f32, height: f32, keyboard: f32) -> Option<Rect> {
    Some(Rect::new(
        0.,
        height - keyboard - PAGER_HEIGHT,
        width,
        PAGER_HEIGHT,
    ))
}

/// The decision in `layout_for`, one window per row: keyboard heights from
/// the #265 Simulator runs (r04 to r14) and the earlier pager band tests.
#[gpui::test]
fn the_pager_band_gives_way_only_to_the_terminal_minimum(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    // Two panes to page through: the band is wanted (#283).
    view.update(cx, |app, _| panes(app, 2));
    // (case, width, height, keyboard) -> (band, terminal height)
    let cases: [Case; 10] = [
        // The issue: 744 - 428 - 52 - 82 = 182 < 206 with the band, so the
        // band goes and the terminal keeps 234.
        (
            "iPad mini (A17 Pro) landscape",
            1133.,
            744.,
            Keyboard::Docked(428.),
            None,
            Some(744. - 428. - CHROME),
        ),
        (
            "iPad mini (A20 Pro) landscape",
            1158.,
            756.,
            Keyboard::Docked(428.),
            None,
            Some(756. - 428. - CHROME),
        ),
        // Room for the band: it stays, the terminal as before.
        (
            "iPad mini (A17 Pro) portrait",
            744.,
            1133.,
            Keyboard::Docked(340.),
            pager(744., 1133., 340.),
            Some(1133. - 340. - PAGER_HEIGHT - CHROME),
        ),
        (
            "iPad mini (5th generation) landscape",
            1024.,
            768.,
            Keyboard::Docked(408.),
            pager(1024., 768., 408.),
            Some(768. - 408. - PAGER_HEIGHT - CHROME),
        ),
        (
            "iPad Pro 13-inch landscape",
            1376.,
            1032.,
            Keyboard::Docked(498.),
            pager(1376., 1032., 498.),
            Some(1032. - 498. - PAGER_HEIGHT - CHROME),
        ),
        (
            "iPad Air 11-inch landscape",
            1210.,
            834.,
            Keyboard::Docked(320.),
            pager(1210., 834., 320.),
            Some(834. - 320. - PAGER_HEIGHT - CHROME),
        ),
        // Too small even without the band: the band stays.
        (
            "short window",
            1133.,
            600.,
            Keyboard::Docked(428.),
            pager(1133., 600., 428.),
            None,
        ),
        // No pager band to begin with: unchanged.
        (
            "iPad mini landscape, hardware keyboard",
            1133.,
            744.,
            Keyboard::Hardware(387.),
            None,
            Some(744. - 387. - CHROME),
        ),
        // #276 layout D: no in-app key band; the accessory row below the
        // floating keyboard takes its height.
        (
            "iPad mini landscape, floating keyboard",
            1133.,
            744.,
            Keyboard::Floating,
            None,
            Some(744. - ROW_INSET - CHROME),
        ),
        (
            "Mac",
            1280.,
            800.,
            Keyboard::None,
            None,
            Some(800. - CHROME),
        ),
    ];
    for (case, width, height, keyboard, band, terminal) in cases {
        let got = view.update(cx, |app, _| layout(app, width, height, keyboard));
        assert_eq!(got, (band, terminal), "{case}: {keyboard:?}");
        if let Some(terminal) = terminal {
            assert!(terminal >= TERMINAL_MIN_HEIGHT, "{case}: fixture");
        }
    }
}

/// The same decision on screen: with room (portrait) the pager band shows;
/// at the issue's size (landscape) the terminal draws with the keyboard up
/// and neither the pager band nor Window too small. The frames are read right
/// after the keyboard rises. (The private peer's cursor is on row 15; a
/// resize to the 13 rows of 234 pt moves it onto the last row,
/// `mock_peer/resize.rs`, so the link stays.)
#[gpui::test]
fn ipad_mini_landscape_draws_the_terminal_over_a_docked_keyboard(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, _) = mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    cx.simulate_resize(size(px(744.), px(1133.)));
    wait_for_terminal(&view, cx);
    set_insets(&view, cx, 340., false);
    let band = cx
        .debug_bounds("shell-pager-band")
        .unwrap_or_else(|| panic!("portrait lost the pager band"));
    assert_eq!(band.size, size(px(744.), px(PAGER_HEIGHT)));
    assert_eq!(band.bottom(), px(1133. - 340.));

    cx.simulate_resize(size(px(1133.), px(744.)));
    set_insets(&view, cx, 428., false);
    assert!(
        cx.debug_bounds("shell-too-small").is_none(),
        "Window too small over the docked keyboard"
    );
    assert!(cx.debug_bounds("shell-pager-band").is_none());
    let terminal = cx
        .debug_bounds("shell-terminal")
        .unwrap_or_else(|| panic!("terminal"));
    assert_eq!(terminal.size.height, px(744. - 428. - CHROME));
}

/// #283: with one pane in the focused tab there is nothing to page through,
/// so no window has the pager band and the terminal keeps its 52 pt; the
/// accessory row's inset under a floating keyboard and the layouts without a band are
/// as with two panes. The same windows as the two-pane table above.
#[gpui::test]
fn one_pane_has_no_pager_band_and_the_terminal_keeps_its_height(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |app, _| panes(app, 1));
    let cases: [Case; 10] = [
        (
            "iPad mini (A17 Pro) landscape",
            1133.,
            744.,
            Keyboard::Docked(428.),
            None,
            Some(744. - 428. - CHROME),
        ),
        (
            "iPad mini (A20 Pro) landscape",
            1158.,
            756.,
            Keyboard::Docked(428.),
            None,
            Some(756. - 428. - CHROME),
        ),
        // The owner's screenshot: the band's 52 pt go to the terminal.
        (
            "iPad mini (A17 Pro) portrait",
            744.,
            1133.,
            Keyboard::Docked(340.),
            None,
            Some(1133. - 340. - CHROME),
        ),
        (
            "iPad mini (5th generation) landscape",
            1024.,
            768.,
            Keyboard::Docked(408.),
            None,
            Some(768. - 408. - CHROME),
        ),
        (
            "iPad Pro 13-inch landscape",
            1376.,
            1032.,
            Keyboard::Docked(498.),
            None,
            Some(1032. - 498. - CHROME),
        ),
        (
            "iPad Air 11-inch landscape",
            1210.,
            834.,
            Keyboard::Docked(320.),
            None,
            Some(834. - 320. - CHROME),
        ),
        (
            "short window",
            1133.,
            600.,
            Keyboard::Docked(428.),
            None,
            None,
        ),
        (
            "iPad mini landscape, hardware keyboard",
            1133.,
            744.,
            Keyboard::Hardware(387.),
            None,
            Some(744. - 387. - CHROME),
        ),
        (
            "iPad mini landscape, floating keyboard",
            1133.,
            744.,
            Keyboard::Floating,
            None,
            Some(744. - ROW_INSET - CHROME),
        ),
        (
            "Mac",
            1280.,
            800.,
            Keyboard::None,
            None,
            Some(800. - CHROME),
        ),
    ];
    for (case, width, height, keyboard, band, terminal) in cases {
        let got = view.update(cx, |app, _| layout(app, width, height, keyboard));
        assert_eq!(got, (band, terminal), "{case}: {keyboard:?}");
    }
}

/// #283 on screen, iPad mini portrait over a docked 340 pt keyboard with the
/// private peer: its two panes draw the pager band at 52 pt above the
/// keyboard; with the focused tab down to one pane the band goes and the
/// terminal is 52 pt taller, while the keyboard still shows one pane at a
/// time (`pager_available_at`, Herdr 2's `focus_only`), so a split made with
/// the keyboard up does not tile.
#[gpui::test]
fn the_pager_band_follows_the_pane_count_on_screen(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, _) = mock_peer::connect_recorded(1).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| install(app, client));
    cx.simulate_resize(size(px(744.), px(1133.)));
    wait_for_terminal(&view, cx);
    set_insets(&view, cx, 340., false);
    assert!(
        view.update(cx, |app, _| app.pager_has_pages()),
        "fixture: the private peer's tab has two panes"
    );
    let band = cx
        .debug_bounds("shell-pager-band")
        .unwrap_or_else(|| panic!("two panes lost the pager band"));
    assert_eq!(band.size, size(px(744.), px(PAGER_HEIGHT)));
    assert_eq!(band.bottom(), px(1133. - 340.));
    assert!(view.update_in(cx, |app, window, _| app.pager_available_at(window)));
    let with_band = cx
        .debug_bounds("shell-terminal")
        .unwrap_or_else(|| panic!("terminal"));

    // The focused tab keeps only its focused pane.
    view.update(cx, |app, cx| {
        let mut one = app
            .terminal
            .live
            .snapshot
            .as_deref()
            .cloned()
            .unwrap_or_else(|| panic!("snapshot"));
        let focused = one.focused_pane_id.clone();
        let tab = one.focused_tab_id.clone();
        one.panes.retain(|pane| {
            Some(&pane.tab_id) != tab.as_ref() || Some(&pane.pane_id) == focused.as_ref()
        });
        app.terminal.live.snapshot = Some(Arc::new(one));
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!view.update(cx, |app, _| app.pager_has_pages()));
    assert!(
        cx.debug_bounds("shell-pager-band").is_none(),
        "an empty pager band with one pane"
    );
    assert!(view.update_in(cx, |app, window, _| app.pager_available_at(window)));
    let terminal = cx
        .debug_bounds("shell-terminal")
        .unwrap_or_else(|| panic!("terminal"));
    assert_eq!(
        terminal.size.height - with_band.size.height,
        px(PAGER_HEIGHT)
    );
    assert_eq!(terminal.size.height, px(1133. - 340. - CHROME));
}
