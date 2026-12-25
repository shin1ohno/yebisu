//! The search bar among the app's other surfaces: a sheet over it, another
//! terminal under it, and taps.
#![allow(clippy::unwrap_used)]
use super::regression_tests::{barrier, edit, install, on, open, typed};
use crate::{app::Smoke, find::State, input_port::world::field, input_target::Until};
use gpui::{Entity, EntityInputHandler, Modifiers, TestAppContext, VisualTestContext, point, px};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::sync::mpsc::Receiver;

fn searching(
    cx: &mut TestAppContext,
) -> (
    Entity<Smoke>,
    Receiver<ClientMessage>,
    &mut VisualTestContext,
) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (client, receipts) = crate::find::peer::connect_search_only().unwrap();
    install(&view, cx, "surfaces", client);
    open(&view, cx);
    (view, receipts, cx)
}

/// Settings over the search takes the keys, and gives them back with the
/// query as it was.
#[gpui::test]
fn a_sheet_over_the_search_hands_it_back(cx: &mut TestAppContext) {
    let (view, receipts, cx) = searching(cx);
    cx.simulate_input("need");
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.settings_modal && this.find.is_some());
        assert!(!this.field_has_cursor(field::FIND));
    });
    cx.simulate_keystrokes("q escape");
    cx.run_until_parked();
    cx.simulate_input("le");
    view.read_with(cx, |this, _| {
        assert!(!this.settings_modal && this.field_has_cursor(field::FIND));
        assert_eq!(typed(this).text(), "needle");
        assert_eq!(this.find.as_ref().unwrap().search.query, "needle");
    });
    assert!(barrier(&view, cx, &receipts, "sheet").is_empty());
}

/// The person goes to another terminal: the search closes, and what they
/// type next waits for the terminal they asked for.
#[gpui::test]
fn going_to_another_terminal_closes_the_search(cx: &mut TestAppContext) {
    let (view, receipts, cx) = searching(cx);
    edit(&view, cx, "needle");
    on(&view, cx, |this, _, cx| {
        this.terminal
            .switch
            .ask(Until::Projection, std::time::Instant::now());
        this.poll_find(cx);
        assert!(this.find.is_none(), "the search stayed");
    });
    cx.run_until_parked();
    on(&view, cx, |this, window, cx| {
        this.replace_text_in_range(None, "x", window, cx);
        let shown = crate::input_target::place(&this.terminal.live, this.terminal.link.generation)
            .map(|(target, _)| target);
        this.terminal.switch.end_projection(shown);
    });
    assert_eq!(
        barrier(&view, cx, &receipts, "switch"),
        [ClientPaneInputEvent::TextCommit("x".into())]
    );
}

/// The connection is lost under the search: it stays and says so, typing
/// goes on in it, and a tap on the terminal closes it.
#[gpui::test]
fn a_tap_closes_a_search_whose_terminal_is_gone(cx: &mut TestAppContext) {
    let (view, receipts, cx) = searching(cx);
    let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
    cx.simulate_click(grid.center(), Modifiers::none());
    cx.simulate_input("nee");
    on(&view, cx, |this, _, cx| {
        assert_eq!(typed(this).text(), "nee", "a tap took the cursor");
        // A new connection of the same host has a mailbox of its own.
        let live = this.terminal.link.inbox.lock().unwrap().clone();
        this.terminal.link.inbox = std::sync::Arc::new(std::sync::Mutex::new(live));
        this.poll_find(cx);
        assert_eq!(this.find.as_ref().unwrap().search.state, State::Closed);
    });
    cx.simulate_input("dle");
    view.read_with(cx, |this, _| assert_eq!(typed(this).text(), "needle"));
    cx.simulate_click(grid.center(), Modifiers::none());
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert!(this.find.is_none(), "the tap did not close it");
        assert!(this.terminal_has_keys());
    });
    assert!(
        barrier(&view, cx, &receipts, "tap")
            .iter()
            .all(|event| !matches!(event, ClientPaneInputEvent::TextCommit(_)))
    );
}

#[gpui::test]
fn a_tap_places_the_caret(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = searching(cx);
    cx.simulate_input("terminal");
    cx.run_until_parked();
    let drawn = cx
        .debug_bounds("terminal-search-field")
        .unwrap_or_else(|| panic!("the field is not painted"));
    let fifth = on(&view, cx, |this, window, cx| {
        this.bounds_for_range(5..5, drawn, window, cx)
    })
    .unwrap_or_else(|| panic!("no caret bounds"));
    assert!(drawn.contains(&fifth.origin));
    let at = point(fifth.origin.x + px(1.), drawn.center().y);
    cx.simulate_click(at, Modifiers::none());
    cx.simulate_input("-");
    view.read_with(cx, |this, _| assert_eq!(typed(this).text(), "termi-nal"));
}
