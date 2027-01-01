//! Dragging a pane's scroll thumb (terminal_wheel/scrollbar.rs).
use super::*;
use gpui::MouseButton;

fn history(id: &str, x: u16, width: u16, offset: u64, max: u64) -> PaneSurfacePane {
    let mut pane = pane(id, x, width, 24);
    pane.scroll = Some(PaneSurfaceScrollMetrics {
        offset_from_bottom: offset,
        max_offset_from_bottom: max,
        viewport_rows: 24,
    });
    pane
}

/// The corners of `pane`'s track as drawn, a little inside its last column.
pub(super) fn track(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    pane: &str,
) -> (Point<Pixels>, Point<Pixels>) {
    let body = view.read_with(cx, |this, _| {
        let Some((_, surface)) = this.terminal.coherent_frame() else {
            panic!("coherent frame");
        };
        let g = this.terminal.geometry;
        let framed = g.framed_panes(&surface);
        framed
            .iter()
            .find(|placement| placement.pane.pane_id == pane)
            .map_or_else(
                || {
                    let Some(only) = surface.panes.first() else {
                        panic!("pane");
                    };
                    let rect = only.inner_rect;
                    let of = |cells: u16, cell: f32| px(f32::from(cells) * cell);
                    Bounds::new(
                        g.grid.origin + point(of(rect.x, g.cell_width), of(rect.y, g.cell_height)),
                        size(of(rect.width, g.cell_width), of(rect.height, g.cell_height)),
                    )
                },
                |placement| placement.body,
            )
    });
    let inside = point(px(3.), px(2.));
    (
        body.top_right() + point(-inside.x, inside.y),
        body.bottom_right() - inside,
    )
}

pub(super) fn drag(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    from: Point<Pixels>,
    to: Point<Pixels>,
) {
    ready(view, cx);
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    for step in 1..=10 {
        let at = from + (to - from) * (step as f32 / 10.);
        cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    }
    ready(view, cx);
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    arrived(view, cx);
}

/// Runs the app's timer until the thumb's last place was asked for.
fn arrived(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.handoff.thumb.is_some()
    }) {
        assert!(Instant::now() < deadline, "the thumb never arrived");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Nothing was selected and no pane got a key or the mouse.
fn only_scrolled(view: &Entity<Smoke>, cx: &mut VisualTestContext, sent: &[ClientMessage]) {
    view.read_with(cx, |this, _| assert!(this.handoff.selection.is_none()));
    let input =
        |message: &ClientMessage| matches!(message, ClientMessage::ClientShellPaneInput { .. });
    assert!(!sent.iter().any(input), "{sent:?}");
}

fn asked(sent: &[ClientMessage]) -> Vec<(String, u64)> {
    pane_scrolls(sent)
        .iter()
        .map(|asked| {
            let pane = asked["pane_id"].as_str().unwrap_or_default().to_owned();
            (pane, asked["offset_from_bottom"].as_u64().unwrap_or(9_999))
        })
        .collect()
}

/// herdr-app #277: the thumb at the bottom, dragged to the top of its track,
/// shows the oldest row; half way up is half the history. The pointer may
/// leave the pane, and nothing is asked for twice.
#[gpui::test]
fn issue_277_the_scroll_thumb_drags_through_the_history(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected_with(cx, mock_peer::connect_quiet_scroll);
    install(&view, cx, vec![history(FOCUSED, 0, 80, 0, 976)]);
    let (top, bottom) = track(&view, cx, FOCUSED);
    messages(&view, cx, &wire);
    drag(&view, cx, bottom, top + point(px(40.), px(-60.)));
    let sent = messages(&view, cx, &wire);
    only_scrolled(&view, cx, &sent);
    let asked_for = asked(&sent);
    assert_eq!(asked_for.last(), Some(&(FOCUSED.to_owned(), 976)));
    assert!(
        asked_for.windows(2).all(|pair| pair[0].1 < pair[1].1),
        "{asked_for:?}"
    );
    // The peer never moves the pane: the thumb is at the bottom still.
    let thumb = 24. / 2.;
    let middle = point(bottom.x, (top.y + bottom.y) / 2.);
    drag(&view, cx, bottom - point(px(0.), px(thumb - 2.)), middle);
    let half = asked(&messages(&view, cx, &wire));
    let Some((_, rows)) = half.last() else {
        panic!("no request");
    };
    assert!((478..=498).contains(rows), "{rows}");
}

/// herdr-app #226: any pane of a split has its own thumb, also one whose
/// program reads the mouse. A finger holds it first; a pan from there still
/// scrolls the usual way, and a click that never moves is a tap.
#[gpui::test]
fn issue_226_a_held_finger_drags_the_thumb_and_a_pan_or_tap_does_not(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected_with(cx, mock_peer::connect_quiet_scroll);
    let mut other = history(OTHER, 41, 39, 0, 1000);
    other.mouse_reporting = true;
    install(&view, cx, vec![history(FOCUSED, 0, 40, 0, 500), other]);
    messages(&view, cx, &wire);
    let (top, bottom) = track(&view, cx, OTHER);
    drag(&view, cx, bottom, top);
    let sent = messages(&view, cx, &wire);
    only_scrolled(&view, cx, &sent);
    assert_eq!(asked(&sent).last(), Some(&(OTHER.to_owned(), 1000)));

    let (top, bottom) = track(&view, cx, FOCUSED);
    // A finger is not as exact as a pointer.
    let beside = bottom - point(px(12.), px(0.));
    let touch = |cx: &mut VisualTestContext, phase, position| {
        ready(&view, cx);
        cx.simulate_event(TouchEvent {
            id: TouchId(226),
            phase,
            position,
            predicted_position: None,
            force: None,
        });
        cx.run_until_parked();
    };
    touch(cx, TouchPhase::Started, beside);
    // A frame drawn meanwhile asks for the window's size, which this peer
    // never answers; the hold itself must find the terminal ready.
    cx.executor().advance_clock(Duration::from_millis(490));
    cx.run_until_parked();
    ready(&view, cx);
    cx.executor().advance_clock(Duration::from_millis(11));
    cx.run_until_parked();
    touch(cx, TouchPhase::Moved, beside - point(px(0.), px(100.)));
    touch(cx, TouchPhase::Moved, top);
    touch(cx, TouchPhase::Ended, top);
    arrived(&view, cx);
    let sent = messages(&view, cx, &wire);
    only_scrolled(&view, cx, &sent);
    assert_eq!(asked(&sent).last(), Some(&(FOCUSED.to_owned(), 500)));
    view.read_with(cx, |this, _| assert!(this.edit_menu.gesture.is_none()));

    touch(cx, TouchPhase::Started, beside);
    let row = cell_height(&view, cx);
    for step in 1..=4 {
        std::thread::sleep(Duration::from_millis(8));
        let by = px(step as f32 * row);
        touch(cx, TouchPhase::Moved, beside - point(px(0.), by));
    }
    touch(cx, TouchPhase::Cancelled, beside);
    assert_eq!(asked(&messages(&view, cx, &wire)), [], "a pan");

    drag(&view, cx, bottom, bottom - point(px(1.), px(1.)));
    assert_eq!(asked(&messages(&view, cx, &wire)), [], "a click");
    view.read_with(cx, |this, _| {
        assert!(this.handoff.passive_highlight, "a click is a tap");
        assert!(!this.handoff.blocks_input());
    });
}

/// A press on the thumb that never moves is a tap on the cell under it, also
/// for a program that reads the mouse; a drag of it sends that program none.
#[gpui::test]
fn a_click_on_the_thumb_reaches_the_program_under_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected_with(cx, mock_peer::connect_quiet_scroll);
    let mut only = history(FOCUSED, 0, 80, 0, 976);
    only.mouse_reporting = true;
    install(&view, cx, vec![only]);
    let (top, bottom) = track(&view, cx, FOCUSED);
    messages(&view, cx, &wire);
    drag(&view, cx, bottom, bottom);
    let kinds: Vec<_> = wheels(&view, cx, &wire)
        .into_iter()
        .map(|(_, kind, _)| kind)
        .collect();
    let left = sheprd_client::protocol::ClientMouseButton::Left;
    assert_eq!(
        kinds,
        [ClientMouseKind::Down(left), ClientMouseKind::Up(left)]
    );
    drag(&view, cx, bottom, top);
    let sent = messages(&view, cx, &wire);
    only_scrolled(&view, cx, &sent);
    assert_eq!(asked(&sent).last(), Some(&(FOCUSED.to_owned(), 976)));
}
