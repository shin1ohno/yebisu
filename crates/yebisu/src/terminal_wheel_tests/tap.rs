//! App Store review 14733968688 (a rival's): tapping an option or the confirm
//! mark of an agent's question did nothing. The question is the agent's own
//! terminal program, which reads the mouse.
use super::{herdr2, *};
use gpui::MouseButton;
use sheprd_client::protocol::ClientMouseButton;

/// Presses `from` and releases `to`, as a finger's tap or a click arrives.
fn press(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    (from, to): (Point<Pixels>, Point<Pixels>),
    modifiers: Modifiers,
) {
    cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
    if from != to {
        cx.simulate_mouse_move(to, MouseButton::Left, modifiers);
    }
    ready(view, cx);
    cx.simulate_mouse_up(to, MouseButton::Left, modifiers);
}

/// The centre of a cell of the single grid.
fn cell(view: &Entity<Smoke>, cx: &mut VisualTestContext, column: u16, row: u16) -> Point<Pixels> {
    view.read_with(cx, |this, _| {
        let g = this.terminal.geometry;
        g.grid.origin
            + point(
                px((f32::from(column) + 0.5) * g.cell_width),
                px((f32::from(row) + 0.5) * g.cell_height),
            )
    })
}

type Seen = (String, ClientMouseKind, ClientMousePosition);

/// The mouse events each pane received, in order.
fn mouse(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> Vec<Seen> {
    let mut seen = Vec::new();
    for message in messages(view, cx, wire) {
        if let ClientMessage::ClientShellPaneInput { pane_id, events } = message {
            seen.extend(events.into_iter().filter_map(|event| match event {
                ClientPaneInputEvent::Mouse { kind, position, .. } => {
                    Some((pane_id.clone(), kind, position))
                }
                _ => None,
            }));
        }
    }
    seen
}

fn click(pane: &str, column: u16, row: u16) -> [Seen; 2] {
    [ClientMouseKind::Down, ClientMouseKind::Up].map(|kind| {
        (
            pane.to_owned(),
            kind(ClientMouseButton::Left),
            ClientMousePosition::Cell { column, row },
        )
    })
}

#[gpui::test]
fn review_14733968688_a_tap_presses_a_programs_button(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    let none = Modifiers::none();
    for drag_select in [true, false] {
        view.update(cx, |this, _| this.handoff.drag_select = drag_select);
        // Each tap on a row of its own, so two are never a double tap.
        let row = if drag_select { 3 } else { 8 };
        let at = cell(&view, cx, 5, row);
        press(&view, cx, (at, at), none);
        assert_eq!(
            mouse(&view, cx, &wire),
            click(FOCUSED, 5, row),
            "Start: Drag {drag_select}"
        );
        view.read_with(cx, |this, _| {
            assert!(!this.handoff.blocks_input(), "the terminal still types");
        });
    }
}

/// A press that selects, asks for a word or is kept from the program.
#[gpui::test]
fn review_14733968688_a_drag_or_a_shift_click_stays_the_apps(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    let (from, to) = (cell(&view, cx, 5, 3), cell(&view, cx, 9, 3));
    press(&view, cx, (from, to), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), [], "a drag");
    view.read_with(cx, |this, _| assert!(this.handoff.blocks_input()));
    view.update(cx, |this, _| this.end_selection());
    let shift = Modifiers {
        shift: true,
        ..Modifiers::none()
    };
    let at = cell(&view, cx, 5, 12);
    press(&view, cx, (at, at), shift);
    assert_eq!(mouse(&view, cx, &wire), [], "Shift");
}

/// A shell reads no mouse, and history is not the program's screen.
#[gpui::test]
fn review_14733968688_a_tap_elsewhere_sends_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let history = PaneSurfaceScrollMetrics {
        offset_from_bottom: 4,
        max_offset_from_bottom: 90,
        viewport_rows: 24,
    };
    for (row, reads, scroll) in [(3, false, None), (9, true, Some(history))] {
        install(
            &view,
            cx,
            single(|pane| {
                pane.mouse_reporting = reads;
                pane.scroll = scroll;
            }),
        );
        let at = cell(&view, cx, 5, row);
        press(&view, cx, (at, at), Modifiers::none());
        assert_eq!(mouse(&view, cx, &wire), [], "reads the mouse: {reads}");
    }
}

/// The first tap on another pane only gives it the keys (herdr-app #1412);
/// the next one is that pane's, in its own cells.
#[gpui::test]
fn review_14733968688_a_tap_goes_to_the_pane_under_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let mut other = pane(OTHER, 41, 39, 24);
    other.mouse_reporting = true;
    install(&view, cx, vec![pane(FOCUSED, 0, 40, 24), other]);
    let at = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.clone();
        let surface = surface.unwrap_or_else(|| panic!("surface"));
        let g = this.terminal.geometry;
        let placed = g.framed_panes(&surface);
        let placed = placed.iter().find(|p| p.pane.pane_id == OTHER);
        let body = placed.unwrap_or_else(|| panic!("the other pane")).body;
        body.origin + point(px(2.5 * g.cell_width), px(1.5 * g.cell_height))
    });
    press(&view, cx, (at, at), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), [], "it brings the pane forward");
    view.update(cx, |this, _| {
        let live = &mut this.terminal.live;
        let snapshot = live.snapshot.as_mut().unwrap_or_else(|| panic!("snapshot"));
        Arc::make_mut(snapshot).focused_pane_id = Some(OTHER.into());
    });
    let at = at
        + view.read_with(cx, |this, _| {
            point(px(0.), px(this.terminal.geometry.cell_height * 5.))
        });
    press(&view, cx, (at, at), Modifiers::none());
    assert_eq!(mouse(&view, cx, &wire), click(OTHER, 2, 6));
}

/// Herdr 2: the pane's own emulator writes the press as the program asked.
#[gpui::test]
fn review_14733968688_a_tap_reaches_a_herdr2_program(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let wire = herdr2::start(&view, cx, "review-14733968688");
    herdr2::pump(&view, cx, |this| this.terminal.input.ready);
    herdr2::typed(&view, cx, &wire, herdr2::REPORT_MOUSE);
    herdr2::pump(&view, cx, |this| {
        let surface = this.terminal.live.surface.as_ref();
        this.terminal.input.ready && surface.is_some_and(|s| s.panes[0].mouse_reporting)
    });
    let at = cell(&view, cx, 5, 3);
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    let (_, writes) = herdr2::typed(&view, cx, &wire, "after-tap");
    let written = writes.iter().flat_map(|(_, bytes)| bytes.clone()).collect();
    let written = String::from_utf8(written).unwrap_or_else(|e| panic!("{e}"));
    assert!(written.contains("\x1b[<0;6;4M\x1b[<0;6;4m"), "{written:?}");
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, position: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(14),
        phase,
        position,
        predicted_position: None,
        force: None,
    });
}

/// GPUI's own recognizer decides what the finger did. The mouse events that
/// are no wheel must come from the tap alone.
#[gpui::test]
fn review_14733968688_a_pan_or_a_hold_presses_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    let clicks = |cx: &mut VisualTestContext| {
        let mut seen = mouse(&view, cx, &wire);
        seen.retain(|(_, kind, _)| {
            matches!(kind, ClientMouseKind::Down(_) | ClientMouseKind::Up(_))
        });
        seen
    };
    let at = cell(&view, cx, 5, 3);
    ready(&view, cx);
    finger(cx, TouchPhase::Started, at);
    for step in 1..=8 {
        finger(
            cx,
            TouchPhase::Moved,
            at + point(px(0.), px(step as f32 * 10.)),
        );
    }
    // Back where it started, so only the motion tells it from a tap.
    finger(cx, TouchPhase::Moved, at);
    ready(&view, cx);
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
    assert_eq!(clicks(cx), [], "a pan");

    let at = cell(&view, cx, 5, 8);
    finger(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
    ready(&view, cx);
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
    assert_eq!(clicks(cx), [], "a hold");
    view.update(cx, |this, _| this.end_selection());
    cx.executor().advance_clock(Duration::from_secs(2));

    let at = cell(&view, cx, 5, 13);
    finger(cx, TouchPhase::Started, at);
    ready(&view, cx);
    finger(cx, TouchPhase::Ended, at);
    cx.run_until_parked();
    assert_eq!(clicks(cx), click(FOCUSED, 5, 13), "a tap");
}

/// A pointer released where it was pressed, after something else happened.
#[gpui::test]
fn review_14733968688_a_press_that_moved_or_scrolled_is_no_tap(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    let none = Modifiers::none();
    // Without Start: Drag no selection says that the pointer moved.
    view.update(cx, |this, _| this.handoff.drag_select = false);
    let (at, away) = (cell(&view, cx, 5, 3), cell(&view, cx, 9, 3));
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    cx.simulate_mouse_move(away, MouseButton::Left, none);
    cx.simulate_mouse_move(at, MouseButton::Left, none);
    ready(&view, cx);
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    assert_eq!(mouse(&view, cx, &wire), [], "there and back");

    let at = cell(&view, cx, 5, 8);
    cx.simulate_mouse_down(at, MouseButton::Left, none);
    cx.simulate_event(ScrollEvent {
        position: at,
        delta: ScrollDelta::Pixels(point(px(0.), px(1.))),
        modifiers: none,
        touch_phase: TouchPhase::Started,
        source: ScrollSource::Pointer,
    });
    ready(&view, cx);
    cx.simulate_mouse_up(at, MouseButton::Left, none);
    assert_eq!(mouse(&view, cx, &wire), [], "scrolled under the pointer");
}

/// Typing waits while a range is selected; the tap that ends it is not an
/// answer to the program, the next one is.
#[gpui::test]
fn review_14733968688_the_tap_that_ends_a_selection_only_ends_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    install(&view, cx, single(|pane| pane.mouse_reporting = true));
    let none = Modifiers::none();
    let range = (cell(&view, cx, 5, 3), cell(&view, cx, 9, 3));
    press(&view, cx, range, none);
    view.read_with(cx, |this, _| assert!(this.handoff.blocks_input()));
    let at = cell(&view, cx, 5, 8);
    press(&view, cx, (at, at), none);
    view.read_with(cx, |this, _| assert!(!this.handoff.blocks_input()));
    assert_eq!(mouse(&view, cx, &wire), [], "it ended the selection");
    let at = cell(&view, cx, 5, 13);
    press(&view, cx, (at, at), none);
    assert_eq!(mouse(&view, cx, &wire), click(FOCUSED, 5, 13));
}
