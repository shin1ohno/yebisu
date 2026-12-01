//! T4: option B's link card and the wheel. A scroll outside an open card
//! closes it and then scrolls exactly as it would have with no card: the
//! same events to the same pane, once. A pan that starts on a link before
//! the long-press delay is a scroll, never a card.
use super::*;

/// The links peer (its frames show the L66 fixture) in an active scene.
fn linked(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected_with(cx, mock_peer::connect_links);
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |_, cx| cx.notify());
    });
    cx.run_until_parked();
    (view, cx, wire)
}

/// The window point of the fixture's plain address.
fn plain(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Point<Pixels> {
    view.update(cx, |this, _| {
        let Some((_, surface)) = this.terminal.coherent_frame() else {
            panic!("coherent frame");
        };
        let Some((_, (column, row))) = crate::terminal_links::qa::targets(&surface)
            .into_iter()
            .find(|(name, _)| *name == "plain")
        else {
            panic!("no plain address");
        };
        let g = this.terminal.geometry;
        g.grid.origin
            + point(
                px((f32::from(column) + 0.5) * g.cell_width),
                px((f32::from(row) + 0.5) * g.cell_height),
            )
    })
}

fn finger(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(68),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
    cx.run_until_parked();
}

/// Shows the card on the plain address: hold past the delay, lift.
fn show_card(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let at = plain(view, cx);
    finger(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
    finger(cx, TouchPhase::Ended, at);
    assert!(
        view.update(cx, |this, _| this.terminal.url_actions.card.is_some()),
        "no card"
    );
}

/// The scripted trace: fractional pans then a momentum step, over the
/// top-left of the grid, well away from the card.
fn trace(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
) -> Vec<(String, ClientMouseKind, u16)> {
    let at = view.update(cx, |this, _| {
        let g = this.terminal.geometry;
        g.grid.origin + point(px(4.5 * g.cell_width), px(1.5 * g.cell_height))
    });
    let row = cell_height(view, cx);
    let mut seen = Vec::new();
    for (delta, phase) in [
        (1.5 * row, TouchPhase::Started),
        (0.75 * row, TouchPhase::Moved),
        (0.75 * row, TouchPhase::Moved),
        (-1.25 * row, TouchPhase::Ended),
    ] {
        scroll(view, cx, at, pixels(0., delta), phase);
        seen.extend(wheels(view, cx, wire));
    }
    seen
}

/// The same trace with and without a card: identical events, and the
/// card is gone after the first outside scroll.
fn same_trace(cx: &mut TestAppContext, mouse_reporting: bool) {
    let baseline = {
        let (view, cx, wire) = linked(cx);
        install(&view, cx, single(|p| p.mouse_reporting = mouse_reporting));
        trace(&view, cx, &wire)
    };
    assert!(!baseline.is_empty(), "the trace sent nothing");
    let (view2, cx2, wire2) = linked(cx);
    install(&view2, cx2, single(|p| p.mouse_reporting = mouse_reporting));
    show_card(&view2, cx2);
    let with_card = trace(&view2, cx2, &wire2);
    assert!(
        view2.update(cx2, |this, _| this.terminal.url_actions.card.is_none()),
        "the outside scroll left the card"
    );
    assert_eq!(with_card, baseline, "the card changed the scroll");
    assert_eq!(cx2.opened_url(), None);
}

#[gpui::test]
fn t4_an_outside_scroll_closes_the_card_and_scrolls_once(cx: &mut TestAppContext) {
    same_trace(cx, true);
}

#[gpui::test]
fn t4_scrollback_scrolls_the_same_with_and_without_a_card(cx: &mut TestAppContext) {
    same_trace(cx, false);
}

/// A pan from a link before the long-press delay: a scroll, no card.
#[gpui::test]
fn t4_a_pan_from_a_link_is_a_scroll(cx: &mut TestAppContext) {
    let (view, cx, wire) = linked(cx);
    install(&view, cx, single(|p| p.mouse_reporting = true));
    ready(&view, cx);
    let at = plain(&view, cx);
    let row = cell_height(&view, cx);
    finger(cx, TouchPhase::Started, at);
    for step in 1..=4 {
        ready(&view, cx);
        finger(
            cx,
            TouchPhase::Moved,
            at + point(px(0.), px(step as f32 * row)),
        );
    }
    ready(&view, cx);
    finger(cx, TouchPhase::Ended, at + point(px(0.), px(4. * row)));
    cx.executor().advance_clock(Duration::from_millis(600));
    cx.run_until_parked();
    assert!(
        view.update(cx, |this, _| this.terminal.url_actions.card.is_none()),
        "a pan showed a card"
    );
    assert!(
        !wheels(&view, cx, &wire).is_empty(),
        "the pan did not scroll"
    );
    assert_eq!(cx.opened_url(), None);
}
