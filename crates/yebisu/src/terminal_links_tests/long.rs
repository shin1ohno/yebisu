//! A long address that a program printed, such as a sign-in link: the person
//! sees all of it in the pane, so one press with Command opens it. Behind
//! other words, or cut by the pane, the card shows it first.
use super::{
    core_open::at,
    tap::{command, connected, finger, press, settle_open},
    touch::connected_held,
};
use crate::{
    app::Smoke,
    terminal_links::{SOFT_WRAP, resolve::receive},
};
use gpui::{Entity, TestAppContext, VisualTestContext};
use serde_json::json;
use sheprd_client::protocol::{CellData, ClientMessage};
use std::{sync::Arc, time::Duration};

/// The row the address starts in; it ends in the middle of a later one.
const FIRST: u16 = 2;

fn address() -> String {
    let start = "https://example.com/sign-in?state=";
    format!("{start}{}", "a1B2c3D4".repeat(46))[..400].to_owned()
}

/// How `address` is printed.
#[derive(Clone, Copy, PartialEq)]
enum Printed {
    /// As text.
    Plain,
    /// As a hyperlink (OSC 8) whose words are the address.
    Itself,
    /// As a hyperlink with other words, as long.
    Other,
    /// As `Itself`, its first row out of the pane.
    Cut,
}

/// Draws the address over several rows and returns a cell in each of them.
fn print(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    printed: Printed,
    herdr2: bool,
) -> Vec<(u16, u16)> {
    let cells = view.update(cx, |this, cx| {
        this.terminal.core_mode = herdr2;
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        let frame = &mut surface.frame;
        for cell in &mut frame.cells {
            *cell = CellData {
                symbol: " ".into(),
                fg: 0,
                bg: 0,
                modifier: 0,
                skip: false,
                hyperlink: None,
            };
        }
        frame.hyperlinks = vec![address()];
        let mut words = match printed {
            Printed::Other => address().replace("example.com", "example.org"),
            _ => address(),
        };
        let width = usize::from(frame.width);
        let mut first = usize::from(FIRST);
        if printed == Printed::Cut {
            words = words.split_off(width);
            first = 0;
        }
        let rows = words.len().div_ceil(width);
        assert!(rows > 3, "{rows} rows of {width}");
        for (index, symbol) in words.chars().enumerate() {
            let cell = &mut frame.cells[first * width + index];
            cell.symbol = symbol.into();
            cell.hyperlink = (printed != Printed::Plain).then_some(0);
            if herdr2 && index % width == width - 1 {
                cell.modifier |= SOFT_WRAP;
            }
        }
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
        (first..first + rows)
            .map(|row| (4, u16::try_from(row).unwrap_or_default()))
            .collect()
    });
    cx.run_until_parked();
    cells
}

fn card(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |this, _| this.terminal.url_actions.card.is_some())
}

fn opens_at_once(cx: &mut TestAppContext, printed: Printed, herdr2: bool) {
    let (view, cx, _wire) = connected(cx);
    for cell in print(&view, cx, printed, herdr2) {
        let point = at(&view, cx, cell);
        press(cx, point, command());
        assert!(!card(&view, cx), "{cell:?} asks first");
        assert_eq!(cx.opened_url(), Some(address()), "{cell:?}");
    }
}

#[gpui::test]
fn a_long_plain_address_opens_at_one_press_on_herdr2(cx: &mut TestAppContext) {
    opens_at_once(cx, Printed::Plain, true);
}

/// Herdr 1 tells where the address ends; nothing else is asked.
#[gpui::test]
fn a_long_plain_address_opens_at_one_press_on_herdr1(cx: &mut TestAppContext) {
    let (view, cx, wire, _answers) = connected_held(cx);
    let cells = print(&view, cx, Printed::Plain, false);
    let point = at(&view, cx, cells[1]);
    press(cx, point, command());
    let id = loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("no request: {e}"));
        if let ClientMessage::ClientShellEndpointRequest { request, .. } = message {
            let request: serde_json::Value =
                serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
            if request["method"] == "pane.link.resolve" {
                break request["id"].as_str().unwrap_or_default().to_owned();
            }
        }
    };
    let width = view.update(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map_or(0, |surface| usize::from(surface.frame.width))
    });
    let length = address().len();
    let regions: Vec<_> = (0..cells.len())
        .map(|row| {
            let end = (length - row * width).min(width) - 1;
            json!({"row": usize::from(FIRST) + row, "start_col": 0, "end_col": end})
        })
        .collect();
    let answer = json!({"id": id, "result": {"type": "pane_link_resolved", "regions": regions}});
    view.update(cx, |this, _| {
        let Ok(mut live) = this.terminal.link.inbox.lock() else {
            panic!("inbox");
        };
        receive(&mut live, &id, &answer);
    });
    settle_open(&view, cx, 5);
    assert!(!card(&view, cx));
    assert_eq!(cx.opened_url(), Some(address()));
}

/// Agents print their sign-in link as a hyperlink of itself.
#[gpui::test]
fn a_long_link_that_shows_itself_opens_at_one_press_on_herdr2(cx: &mut TestAppContext) {
    opens_at_once(cx, Printed::Itself, true);
}

#[gpui::test]
fn a_long_link_that_shows_itself_opens_at_one_press_on_herdr1(cx: &mut TestAppContext) {
    opens_at_once(cx, Printed::Itself, false);
}

/// Two links to one address, one under the other, are not one long link, and
/// each still opens by itself.
#[gpui::test]
fn the_same_link_on_two_rows_opens_from_each(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx);
    cx.update(|window, _| window.activate_window());
    print(&view, cx, Printed::Plain, true);
    let short = "https://example.com/a";
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        let frame = &mut surface.frame;
        frame.hyperlinks = vec![short.into()];
        let width = usize::from(frame.width);
        for row in [12, 13] {
            for (cell, symbol) in frame.cells[row * width..].iter_mut().zip(short.chars()) {
                cell.symbol = symbol.into();
                cell.hyperlink = Some(0);
            }
        }
        this.terminal.live.surface = Some(Arc::new(surface));
        cx.notify();
    });
    cx.run_until_parked();
    for row in [12, 13] {
        let point = at(&view, cx, (4, row));
        // A finger has no preview: only the words can have shown the address.
        cx.simulate_modifiers_change(command());
        finger(cx, point);
        assert!(!card(&view, cx), "row {row}");
        assert_eq!(cx.opened_url().as_deref(), Some(short), "row {row}");
    }
}

/// The preview holds three lines, so a pointer does not see this one whole,
/// and a finger sees no preview.
#[gpui::test]
fn a_long_address_that_is_not_seen_shows_the_card(cx: &mut TestAppContext) {
    for herdr2 in [true, false] {
        for printed in [Printed::Other, Printed::Cut] {
            let (view, cx, _wire) = connected(cx);
            cx.update(|window, _| window.activate_window());
            let cells = print(&view, cx, printed, herdr2);
            let point = at(&view, cx, cells[1]);
            press(cx, point, command());
            assert_eq!(cx.opened_url(), None, "pointer");
            assert!(card(&view, cx), "pointer");
            view.update(cx, |this, _| this.revoke_url_card(None));
            cx.simulate_modifiers_change(command());
            finger(cx, point);
            assert_eq!(cx.opened_url(), None, "finger");
            assert!(card(&view, cx), "finger");
        }
    }
}
