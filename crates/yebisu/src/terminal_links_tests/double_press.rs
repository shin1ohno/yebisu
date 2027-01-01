//! A quick double click or double tap on something that opens an address
//! opens it once, whatever the first press put in the pointer's way, and the
//! rest of it does nothing to what lies under it.
use super::{
    core_open::at,
    localhost::{self, HOST, forward, free_port, sheet},
    mod_links, picker,
    tap::{command, connected, received, settle_open, target},
    terminal,
    touch::{self, card, centre},
};
use crate::{app::Smoke, observation::Observation, terminal_links::qa};
use gpui::{
    Entity, Modifiers, MouseDownEvent, MouseUpEvent, Pixels, Point, TestAppContext,
    VisualTestContext,
};
use std::sync::mpsc::{Receiver, sync_channel};

/// Presses `clicks` at `at`. Each says which press of a run it is, as GPUI
/// makes it: touches sent here would be counted by the real time between
/// them, which a busy machine stretches.
fn presses(
    cx: &mut VisualTestContext,
    at: Point<Pixels>,
    modifiers: Modifiers,
    clicks: impl IntoIterator<Item = usize>,
) {
    for click_count in clicks {
        cx.simulate_event(MouseDownEvent {
            position: at,
            modifiers,
            click_count,
            ..Default::default()
        });
        cx.simulate_event(MouseUpEvent {
            position: at,
            modifiers,
            click_count,
            ..Default::default()
        });
    }
    cx.run_until_parked();
}

/// The app's receipts of the addresses it asked the system to open.
fn receipts(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Receiver<serde_json::Value> {
    let (sender, records) = sync_channel(256);
    view.update(cx, |this, _| {
        this.observation = Observation::injected(sender);
    });
    records
}

fn opens(records: &Receiver<serde_json::Value>) -> usize {
    records
        .try_iter()
        .filter(|record| record["kind"] == "url-open")
        .count()
}

/// The last count of the run may be odd: a triple press is one too.
#[gpui::test]
fn a_double_command_click_opens_a_panes_link_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let records = receipts(&view, cx);
    let at = target(&view, cx, "plain");
    presses(cx, at, command(), [1, 2, 3]);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN));
    assert_eq!(opens(&records), 1);
    view.update(cx, |this, _| assert!(this.handoff.selection.is_none()));
    // The next press is a new one, however soon.
    presses(cx, at, command(), [1]);
    assert_eq!(opens(&records), 1);
    assert_eq!(received(&view, cx, &wire), [], "the terminal got input");
}

/// A tap that opened nothing takes nothing from the press after it.
#[gpui::test]
fn a_command_press_right_after_a_plain_tap_opens(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let records = receipts(&view, cx);
    let at = target(&view, cx, "plain");
    presses(cx, at, Modifiers::default(), [1]);
    assert_eq!(opens(&records), 0);
    presses(cx, at, command(), [2, 3]);
    assert_eq!(opens(&records), 1);
}

/// Herdr 1 is asked where the address ends: one question, one page.
#[gpui::test]
fn a_double_command_click_on_a_wrapped_link_opens_it_once(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    let records = receipts(&view, cx);
    let at = target(&view, cx, "wrapped");
    presses(cx, at, command(), [1]);
    settle_open(&view, cx, 5);
    assert_eq!(opens(&records), 1);
    presses(cx, at, command(), [2]);
    for _ in 0..40 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    assert_eq!(opens(&records), 0, "asked and opened again");
}

#[gpui::test]
fn a_double_tap_on_the_cards_open_opens_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = touch::connected(cx);
    let records = receipts(&view, cx);
    touch::show(&view, cx, "plain");
    let open = centre(cx, "url-card-open");
    presses(cx, open, Modifiers::default(), [1, 2]);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::PLAIN));
    assert_eq!(opens(&records), 1);
    view.update(cx, |this, _| {
        assert!(this.handoff.selection.is_none(), "selected behind the card");
    });
    assert_eq!(received(&view, cx, &wire), [], "the terminal got input");
}

#[gpui::test]
fn a_double_click_on_a_palettes_link_opens_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = crate::palette::tests::support::connected(cx, true);
    picker::three_links(&view, cx);
    let records = receipts(&view, cx);
    picker::open_palette(&view, cx);
    cx.simulate_input("example.org");
    let row = centre(cx, "palette-link-1");
    presses(cx, row, Modifiers::default(), [1, 2]);
    assert_eq!(opens(&records), 1);
    view.update(cx, |this, _| {
        assert!(!this.actions.palette.is_open());
        assert!(this.handoff.selection.is_none(), "selected behind the row");
    });
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "", "the terminal got input");
}

/// With Command held its address is shown, and a press opens it. The words of a
/// mod can be selected or not: the rest of the run does neither again.
#[gpui::test]
fn a_double_command_click_on_a_mods_link_opens_once(cx: &mut TestAppContext) {
    for selectable in [true, false] {
        let (view, cx, at) = mod_links::showing_text(cx, "https://example.com/notes", selectable);
        let records = receipts(&view, cx);
        cx.simulate_modifiers_change(command());
        cx.simulate_mouse_move(at, None, command());
        cx.run_until_parked();
        presses(cx, at, command(), [1, 2, 3]);
        assert_eq!(opens(&records), 1, "selectable: {selectable}");
        view.read_with(cx, |this, _| {
            assert!(this.shell.mod_view.selection.is_none(), "{selectable}");
        });
        presses(cx, at, command(), [1]);
        assert_eq!(opens(&records), 1, "{selectable}: a new press");
        cx.simulate_modifiers_change(Modifiers::default());
        // Without Command a double click takes a word, as on any other.
        presses(cx, at, Modifiers::default(), [1, 2]);
        assert_eq!(opens(&records), 0, "{selectable}: a plain press");
        view.read_with(cx, |this, _| {
            let word = this.shell.mod_view.selection.is_some();
            assert_eq!(word, selectable, "the word");
        });
    }
}

/// Nothing showed the address yet, so the first press brings the card. The
/// second one does not press what the card has there.
#[gpui::test]
fn a_double_command_click_on_a_mods_link_never_answers_its_card(cx: &mut TestAppContext) {
    let (view, cx, at) = mod_links::showing(cx, "https://example.com/notes");
    let records = receipts(&view, cx);
    presses(cx, at, command(), [1]);
    assert!(card(&view, cx).is_some(), "fixture");
    let open = centre(cx, "url-card-open");
    presses(cx, open, command(), [2]);
    assert_eq!(opens(&records), 0);
    presses(cx, open, Modifiers::default(), [1, 2]);
    assert_eq!(opens(&records), 1, "a new press");
}

/// Where the page needs a port forward, the first press opens its sheet. The
/// second one must not answer it, wherever the sheet's button is.
#[gpui::test]
fn a_double_press_on_a_localhost_link_never_answers_the_sheet(cx: &mut TestAppContext) {
    for from in ["pane", "card", "mod", "palette"] {
        let port = free_port();
        let url = format!("http://localhost:{port}/a");
        let (view, cx, at) = match from {
            "mod" => mod_links::showing(&mut *cx, &url),
            _ => localhost::showing(&mut *cx, &url),
        };
        let (at, modifiers) = match from {
            "pane" => (at, command()),
            "card" => {
                touch::hold(cx, at);
                touch::lift(cx, at);
                (centre(cx, "url-card-open"), Modifiers::default())
            }
            "mod" => {
                cx.simulate_modifiers_change(command());
                cx.simulate_mouse_move(at, None, command());
                cx.run_until_parked();
                (at, command())
            }
            _ => {
                picker::open_palette(&view, cx);
                cx.simulate_input(&format!("localhost:{port}"));
                (centre(cx, "palette-link-0"), Modifiers::default())
            }
        };
        let records = receipts(&view, cx);
        presses(cx, at, modifiers, [1]);
        let submit = centre(cx, "forward-submit");
        presses(cx, submit, modifiers, [2]);
        let asked = Some((HOST.into(), port.to_string()));
        assert_eq!(sheet(&view, cx), asked, "{from}");
        view.read_with(cx, |this, _| {
            assert!(this.forwards.entries().is_empty(), "{from}: forwarded");
        });
        assert_eq!(opens(&records), 0, "{from}");
        presses(cx, submit, Modifiers::default(), [1]);
        assert_eq!(sheet(&view, cx), None, "{from}: a new press answers it");
    }
}

#[gpui::test]
fn a_double_press_through_a_forward_opens_once(cx: &mut TestAppContext) {
    let port = free_port();
    let url = format!("http://localhost:{port}/a");
    let (view, cx, at) = localhost::showing(cx, &url);
    forward(&view, cx, HOST, port);
    let records = receipts(&view, cx);
    presses(cx, at, command(), [1, 2]);
    assert_eq!(opens(&records), 1);
}

/// The card stays for the person to read, and a double tap on its button
/// moves the view once and types nothing where it went.
#[gpui::test]
fn a_double_press_on_a_terminals_address_shows_the_card_and_goes_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = crate::palette::tests::support::connected(cx, true);
    let live = [("t1", "shell"), ("t2", "Codex")];
    terminal::show(&view, cx, terminal::TEXT, &live);
    let point = at(&view, cx, terminal::cell_of("t2"));
    presses(cx, point, command(), [1, 2]);
    assert!(card(&view, cx).is_some_and(|card| card.ready_terminal() == Some("t2")));
    view.read_with(cx, |this, _| {
        assert_eq!(terminal::focused(this).as_deref(), Some("t1"), "moved");
    });
    let go = centre(cx, "url-card-go");
    presses(cx, go, Modifiers::default(), [1, 2]);
    terminal::wait_focused(&view, cx, "t2");
    view.update(cx, |this, _| {
        assert!(this.handoff.selection.is_none(), "selected behind the card");
    });
    let mut typed = String::new();
    wire.drain_text(&mut typed);
    assert_eq!(typed, "", "the terminal got input");
}

/// A link whose text is another address shows the card; the rest of the run
/// does not press what the card has there.
#[gpui::test]
fn a_double_command_click_that_shows_the_card_opens_nothing(cx: &mut TestAppContext) {
    let (view, cx, _wire) = touch::connected(cx);
    let at = target(&view, cx, "osc8");
    cx.simulate_modifiers_change(command());
    // No pointer rested there, so nothing showed the address yet.
    presses(cx, at, command(), [1]);
    assert!(card(&view, cx).is_some());
    let open = centre(cx, "url-card-open");
    presses(cx, open, command(), [2]);
    assert_eq!(cx.opened_url(), None);
    assert!(card(&view, cx).is_some());
    presses(cx, open, Modifiers::default(), [1]);
    assert_eq!(cx.opened_url().as_deref(), Some(qa::OSC8));
}
