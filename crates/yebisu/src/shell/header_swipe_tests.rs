//! The header swipe through GPUI's real touch and scroll dispatch, on the
//! Herdr 1 wire peer and on a drawn Herdr 2 tab of three panes.
use crate::{
    app::Smoke,
    mock_peer,
    shell::swipe::touch::{drag, finger, flick, frames, pump, tap, three_panes},
};
use gpui::{
    Entity, Modifiers, Pixels, Point, ScrollDelta, ScrollEvent, ScrollSource, TestAppContext,
    TouchPhase, VisualTestContext, point, px, size,
};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent, ClientShellPopupSurface};
use sheprd_commands::Command;
use std::{
    sync::{Arc, mpsc},
    time::{Duration, Instant},
};

#[path = "header_swipe_tests/busy.rs"]
mod busy;

const TAB_ROW: &str = "shell-tab-row";
const TOP_BAR: &str = "shell-compact-top-bar";

/// A drawn Herdr 2 tab of three panes in a window of `width`, the last pane
/// focused.
fn herdr2(cx: &mut TestAppContext, width: f32) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx, _) = three_panes(cx, "header-swipe");
    cx.simulate_resize(size(px(width), px(1200.)));
    cx.run_until_parked();
    settled(&view, cx);
    (view, cx)
}

fn focused(this: &Smoke) -> Option<usize> {
    let tab = this.core_tabs().into_iter().find(|tab| tab.active)?;
    Some(tab.focused_pane)
}

/// Waits until the drawn frame and the worker's tab agree again.
fn settled(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    pump(view, cx, "settled", |this| this.header_pager().is_some());
    cx.run_until_parked();
}

fn wait_focus(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: usize, what: &str) {
    pump(view, cx, what, |this| {
        focused(this) == Some(pane) && this.header_pager().is_some()
    });
}

/// Lets a wrong request arrive, then checks that `pane` still has the focus.
fn stays(view: &Entity<Smoke>, cx: &mut VisualTestContext, pane: usize, what: &str) {
    let until = Instant::now() + Duration::from_millis(150);
    while Instant::now() < until {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        view.read_with(cx, |this, _| focused(this)),
        Some(pane),
        "{what}"
    );
}

/// The middle of the header, where the tab row has no tab.
fn header(cx: &mut VisualTestContext, selector: &'static str) -> Point<Pixels> {
    cx.debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center()
}

fn scroll(
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    delta: ScrollDelta,
    phase: TouchPhase,
    source: ScrollSource,
) {
    cx.simulate_event(ScrollEvent {
        position: at,
        delta,
        modifiers: Modifiers::none(),
        touch_phase: phase,
        source,
    });
}

/// Two fingers on a trackpad, in points.
fn trackpad(cx: &mut VisualTestContext, at: Point<Pixels>, x: f32, y: f32, phase: TouchPhase) {
    let delta = ScrollDelta::Pixels(point(px(x), px(y)));
    scroll(cx, at, delta, phase, ScrollSource::Pointer);
}

#[gpui::test]
fn a_header_swipe_goes_to_the_next_or_the_previous_pane(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    wait_focus(&view, cx, 2, "the new pane has the focus");
    for (x, pane, what) in [
        (80., 1, "right goes back"),
        (80., 0, "and back again"),
        (-80., 1, "left goes on"),
        (-80., 2, "to the last"),
        (-80., 0, "and around"),
        (80., 2, "and around the other way"),
    ] {
        drag(cx, at, x, 6., TouchPhase::Ended);
        wait_focus(&view, cx, pane, what);
    }
}

#[gpui::test]
fn the_compact_top_bar_turns_panes_too(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 340.);
    let at = header(cx, TOP_BAR);
    assert!(cx.debug_bounds(TAB_ROW).is_none(), "the compact layout");
    drag(cx, at, 80., 6., TouchPhase::Ended);
    wait_focus(&view, cx, 1, "right goes back");
    drag(cx, at, -80., 6., TouchPhase::Ended);
    wait_focus(&view, cx, 2, "left goes on");
    assert!(
        cx.debug_bounds("shell-compact-tabs").is_none(),
        "the swipe opened the tab list under it"
    );
}

/// Two fingers on a trackpad (part of issue 249); its coast and a wheel do
/// nothing.
#[gpui::test]
fn a_trackpad_swipe_turns_one_pane_and_its_coast_none(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    trackpad(cx, at, 20., 2., TouchPhase::Started);
    stays(&view, cx, 2, "20 points are not enough");
    trackpad(cx, at, 20., 0., TouchPhase::Moved);
    wait_focus(&view, cx, 1, "it turns on the way");
    for _ in 0..10 {
        trackpad(cx, at, 30., 0., TouchPhase::Moved);
    }
    trackpad(cx, at, 0., 0., TouchPhase::Ended);
    stays(&view, cx, 1, "the coast turned a pane");
    for _ in 0..5 {
        let notch = ScrollDelta::Lines(point(3., 0.));
        scroll(cx, at, notch, TouchPhase::Moved, ScrollSource::Pointer);
    }
    stays(&view, cx, 1, "a wheel turned a pane");
    trackpad(cx, at, 10., 90., TouchPhase::Started);
    trackpad(cx, at, 60., 90., TouchPhase::Ended);
    stays(&view, cx, 1, "a vertical pan turned a pane");
}

#[gpui::test]
fn a_short_vertical_returned_or_cancelled_swipe_turns_nothing(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    drag(cx, at, -24., 0., TouchPhase::Ended);
    drag(cx, at, -20., 90., TouchPhase::Ended);
    drag(cx, at, -90., 0., TouchPhase::Cancelled);
    finger(cx, TouchPhase::Started, at);
    for x in [-60., -90., -40., -4.] {
        finger(cx, TouchPhase::Moved, at + point(px(x), px(0.)));
    }
    finger(cx, TouchPhase::Ended, at + point(px(-4.), px(0.)));
    stays(&view, cx, 2, "a swipe that is none turned a pane");
}

/// While text is composed, a field is open or lines are being moved, a turn
/// would throw something away.
#[gpui::test]
fn a_header_swipe_waits_for_what_a_turn_would_drop(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            gpui::EntityInputHandler::replace_and_mark_text_in_range(
                this,
                None,
                "にほん",
                None,
                window,
                cx,
            );
        });
    });
    drag(cx, at, 80., 0., TouchPhase::Ended);
    stays(&view, cx, 2, "a composition");
    view.update(cx, |this, _| {
        assert_eq!(this.terminal.input.composition.text, "にほん");
        this.terminal.input.discard();
        this.terminal.input.fresh_gesture();
    });
    // The composition starts under the finger.
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Moved, at + point(px(80.), px(0.)));
    view.update(cx, |this, _| this.terminal.input.mark("に", None));
    finger(cx, TouchPhase::Ended, at + point(px(80.), px(0.)));
    stays(&view, cx, 2, "a composition that starts during the swipe");
    view.update(cx, |this, cx| {
        assert_eq!(this.terminal.input.composition.text, "に");
        this.terminal.input.discard();
        this.terminal.input.fresh_gesture();
        this.toggle_resize_mode();
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, at, 80., 0., TouchPhase::Ended);
    stays(&view, cx, 2, "Resize mode");
    view.update(cx, |this, cx| {
        this.toggle_resize_mode();
        cx.notify();
    });
    settled(&view, cx);
    drag(cx, at, 80., 0., TouchPhase::Ended);
    wait_focus(&view, cx, 1, "nothing is in the way now");
}

/// The host moved the focus under the finger: the swipe was for another view.
#[gpui::test]
fn a_swipe_over_a_tab_that_changed_does_nothing(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    finger(cx, TouchPhase::Started, at);
    finger(cx, TouchPhase::Moved, at + point(px(80.), px(0.)));
    view.update(cx, |this, _| {
        this.run_action(Command::NextPane)
            .unwrap_or_else(|e| panic!("focus: {e}"));
    });
    wait_focus(&view, cx, 0, "the focus moved");
    finger(cx, TouchPhase::Ended, at + point(px(80.), px(0.)));
    stays(&view, cx, 0, "the old swipe turned a pane");
}

/// issue 1494: a coast that started over the terminal and reaches the header
/// turns no pane.
#[gpui::test]
fn issue_1494_momentum_from_the_terminal_turns_no_pane(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    let over = view.read_with(cx, |this, _| this.terminal.geometry.grid.center());
    // A gesture on the header that never ended, then one on the terminal.
    trackpad(cx, at, 10., 0., TouchPhase::Started);
    trackpad(cx, over, 0., -40., TouchPhase::Started);
    for (x, y) in [
        (0., -40.),
        (24., -25.),
        (-30., 12.),
        (-60., -8.),
        (-90., 0.),
    ] {
        trackpad(cx, at, x, y, TouchPhase::Moved);
    }
    trackpad(cx, at, 0., 0., TouchPhase::Ended);
    stays(&view, cx, 2, "momentum turned a pane");
}

/// The buttons in the header stay buttons, right after a flick too.
#[gpui::test]
fn a_tap_right_after_a_header_flick_presses_the_button(cx: &mut TestAppContext) {
    let (view, cx) = herdr2(cx, 2400.);
    let at = header(cx, TAB_ROW);
    let more = header(cx, "shell-more");
    flick(cx, at, 0., 60., |_| {});
    frames(cx, 2);
    tap(cx, more);
    assert!(view.read_with(cx, |this, _| this.shell.frame.overflow_open));
    // The open menu lies over the header and keeps its swipes.
    stays(&view, cx, 2, "no pane turned");
}

/// A connected Herdr 1 terminal in a wide window.
fn herdr1(
    cx: &mut TestAppContext,
    client: sheprd_client::Client,
) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    view.update(cx, |this, cx| {
        this.select_host("header-swipe");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        cx.notify();
    });
    pump(&view, cx, "a tab of two panes", |this| {
        this.header_pager().is_some()
    });
    (view, cx)
}

/// The requests that reach the peer until it is quiet for a moment.
fn requests(receipts: &mpsc::Receiver<ClientMessage>) -> Vec<serde_json::Value> {
    let mut found = Vec::new();
    while let Ok(message) = receipts.recv_timeout(Duration::from_millis(200)) {
        match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => found.push(
                serde_json::from_str(&request).unwrap_or_else(|error| panic!("request: {error}")),
            ),
            ClientMessage::ClientShellPaneInput { events, .. } => {
                assert!(
                    !events
                        .iter()
                        .any(|event| matches!(event, ClientPaneInputEvent::Mouse { .. })),
                    "the terminal got {events:?}"
                );
            }
            _ => {}
        }
    }
    found
}

fn focuses(receipts: &mpsc::Receiver<ClientMessage>) -> Vec<String> {
    requests(receipts)
        .iter()
        .filter(|request| request["method"] == "pane.focus")
        .map(|request| request["params"]["pane_id"].to_string())
        .collect()
}

/// Review 13482258617: one swipe, one request, and none while it is pending.
#[gpui::test]
fn herdr1_gets_one_focus_request_for_one_header_swipe(cx: &mut TestAppContext) {
    let (client, receipts, release) =
        mock_peer::connect_controlled().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    let at = header(cx, TAB_ROW);
    assert!(
        cx.debug_bounds("shell-pane-pager").is_none(),
        "no pager here"
    );
    focuses(&receipts);
    let before = view.read_with(cx, |this, _| {
        this.terminal
            .live
            .snapshot
            .as_ref()
            .and_then(|s| s.focused_pane_id.clone())
    });
    drag(cx, at, -80., 4., TouchPhase::Ended);
    drag(cx, at, -80., 4., TouchPhase::Ended);
    let sent = focuses(&receipts);
    assert_eq!(sent.len(), 1, "{sent:?}");
    release
        .send(())
        .unwrap_or_else(|error| panic!("release: {error}"));
    pump(&view, cx, "the other pane has the focus", |this| {
        this.header_pager().is_some()
            && this
                .terminal
                .live
                .snapshot
                .as_ref()
                .and_then(|s| s.focused_pane_id.clone())
                != before
    });
}

/// A popup and a tab of one pane have nothing to turn to.
#[gpui::test]
fn herdr1_popups_and_single_panes_turn_nothing(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    let at = header(cx, TAB_ROW);
    focuses(&receipts);
    let shown = view.read_with(cx, |this, _| {
        (
            this.terminal.live.snapshot.clone(),
            this.terminal.live.surface.clone(),
        )
    });
    let (Some(snapshot), Some(surface)) = shown else {
        panic!("no frame");
    };
    let mut popup = (*surface).clone();
    popup.popup = Some(Box::new(ClientShellPopupSurface {
        terminal_id: "popup".into(),
        title: "popup".into(),
        width: None,
        height: None,
        frame: surface.frame.clone(),
        mouse_reporting: false,
        sgr_pixel_mouse: false,
        pixel_width: 0,
        pixel_height: 0,
    }));
    view.update(cx, |this, cx| {
        this.terminal.live.surface = Some(Arc::new(popup));
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts), Vec::<String>::new(), "a popup is open");

    let mut single = (*snapshot).clone();
    let focused = single.focused_pane_id.clone();
    single
        .panes
        .retain(|pane| Some(&pane.pane_id) == focused.as_ref());
    view.update(cx, |this, cx| {
        this.terminal.live.surface = Some(surface);
        this.terminal.live.snapshot = Some(Arc::new(single));
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts), Vec::<String>::new(), "one pane");

    view.update(cx, |this, cx| {
        this.terminal.live.snapshot = Some(snapshot);
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts).len(), 1, "two panes and no popup");
}

/// Thirty more tabs, more than the strip has room for.
fn many_tabs(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| {
        let snapshot = this
            .terminal
            .live
            .snapshot
            .as_mut()
            .unwrap_or_else(|| panic!("snapshot"));
        let snapshot = Arc::make_mut(snapshot);
        let first = snapshot
            .tabs
            .iter()
            .find(|tab| Some(&tab.workspace_id) == snapshot.focused_workspace_id.as_ref())
            .cloned()
            .unwrap_or_else(|| panic!("a tab"));
        for n in 0..30 {
            let mut tab = first.clone();
            tab.tab_id = format!("extra-{n}");
            tab.focused = false;
            snapshot.tabs.push(tab);
        }
        cx.notify();
    });
    cx.run_until_parked();
}

fn first_tab(cx: &mut VisualTestContext) -> Pixels {
    cx.debug_bounds("shell-tab-0")
        .unwrap_or_else(|| panic!("first tab"))
        .left()
}

/// More tabs than room: a swipe on the strip scrolls it, as it always did,
/// and one beside it turns the pane.
#[gpui::test]
fn an_overflowing_tab_strip_keeps_its_own_swipes(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    many_tabs(&view, cx);
    focuses(&receipts);
    let start = first_tab(cx);
    let at = header(cx, "shell-tab-strip");
    drag(cx, at, -80., 4., TouchPhase::Ended);
    assert!(first_tab(cx) < start, "the strip did not scroll");
    assert_eq!(focuses(&receipts), Vec::<String>::new());
    let beside = header(cx, "shell-tab-pinned");
    drag(cx, beside, -80., 4., TouchPhase::Ended);
    assert_eq!(focuses(&receipts).len(), 1);
}

/// issue 1494, over the tabs themselves: momentum scrolls them sideways at
/// most, and selects none.
#[gpui::test]
fn issue_1494_momentum_over_the_tabs_selects_none(cx: &mut TestAppContext) {
    let (client, receipts) =
        mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    let (view, cx) = herdr1(cx, client);
    many_tabs(&view, cx);
    requests(&receipts);
    let strip = header(cx, "shell-tab-strip");
    let beside = header(cx, "shell-tab-pinned");
    let over = view.read_with(cx, |this, _| this.terminal.geometry.grid.center());
    let start = first_tab(cx);
    trackpad(cx, over, 0., -40., TouchPhase::Started);
    trackpad(cx, strip, 0., -40., TouchPhase::Moved);
    assert_eq!(first_tab(cx), start, "vertical momentum moved the tabs");
    for at in [strip, beside] {
        for (x, y) in [(0., -25.), (0., 12.), (24., -8.), (-60., 0.), (-90., 0.)] {
            trackpad(cx, at, x, y, TouchPhase::Moved);
        }
    }
    trackpad(cx, beside, 0., 0., TouchPhase::Ended);
    cx.run_until_parked();
    assert_eq!(requests(&receipts), Vec::<serde_json::Value>::new());
}
