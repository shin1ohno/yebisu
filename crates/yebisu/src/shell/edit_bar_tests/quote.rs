//! Quote in a window (herdr-app #1110, #691): a real drag selects, a touch
//! presses the button, and the peer and the clipboard say what they got.
use super::live_output::{drag_select, pump, session};
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{
        Wire, cell, clipboard, connected, range, ready, received, touch, writes,
    },
};
use gpui::{
    ClipboardItem, Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext,
    TouchPhase, VisualTestContext, px, size,
};
use sheprd_client::protocol::PaneSurfaceFrame;
use std::{sync::Arc, time::Duration};

pub(super) type Cell = (u16, u16);

pub(super) fn show(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        edit(&mut surface);
        let surface = Arc::new(surface);
        this.terminal.live.surface = Some(surface.clone());
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = Some(surface),
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    ready(view, cx);
}

/// Writes one symbol a cell over row `row` from its first column.
fn write<'a>(surface: &mut PaneSurfaceFrame, row: u16, symbols: impl IntoIterator<Item = &'a str>) {
    let start = usize::from(row) * usize::from(surface.frame.width);
    for (cell, symbol) in surface.frame.cells[start..].iter_mut().zip(symbols) {
        cell.symbol = symbol.into();
    }
}

/// A connected Herdr 1 terminal that shows `rows` and nothing else.
pub(super) fn showing<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    rows: &[(u16, &str)],
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, host);
    show(&view, cx, |surface| {
        for cell in &mut surface.frame.cells {
            (cell.symbol, cell.skip, cell.hyperlink) = (" ".into(), false, None);
        }
        for (row, text) in rows {
            write(surface, *row, text.split("").filter(|c| !c.is_empty()));
        }
    });
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    (view, cx, wire)
}

/// Presses `clicks` times at `from`, and drags to `to` before the last lift.
fn select(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    (from, to): (Cell, Cell),
    (clicks, alt): (usize, bool),
) {
    ready(view, cx);
    let modifiers = Modifiers {
        alt,
        ..Modifiers::none()
    };
    let (from, to) = (cell(view, cx, from.0, from.1), cell(view, cx, to.0, to.1));
    cx.simulate_mouse_move(from, None, modifiers);
    for click_count in 1..=clicks {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: from,
            modifiers,
            click_count,
            first_mouse: false,
        });
        let position = if click_count == clicks { to } else { from };
        if position != from {
            cx.simulate_mouse_move(position, Some(MouseButton::Left), modifiers);
        }
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position,
            modifiers,
            click_count,
        });
    }
    cx.run_until_parked();
    ready(view, cx);
}

pub(super) fn drag(view: &Entity<Smoke>, cx: &mut VisualTestContext, from: Cell, to: Cell) {
    select(view, cx, (from, to), (1, false));
}

pub(super) fn tap(cx: &mut VisualTestContext, name: &'static str) {
    cx.executor().advance_clock(Duration::from_millis(400));
    cx.run_until_parked();
    let at = cx
        .debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
        .center();
    touch(cx, 7, TouchPhase::Started, at);
    touch(cx, 7, TouchPhase::Ended, at);
    cx.run_until_parked();
}

/// The draft in the open sheet, and its caret.
pub(super) fn draft(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (String, usize) {
    view.read_with(cx, |this, cx| {
        let field = this.compose_field();
        let field = field.unwrap_or_else(|| panic!("no sheet: {}", this.terminal.live.status));
        let shown = field.read(cx).composer().view();
        assert_eq!(shown.selected.start, shown.selected.end, "a caret");
        (shown.text.to_owned(), shown.selected.end)
    })
}

#[track_caller]
pub(super) fn assert_draft(view: &Entity<Smoke>, cx: &mut VisualTestContext, want: &str) {
    let end = want.encode_utf16().count();
    assert_eq!(draft(view, cx), (want.to_owned(), end));
}

pub(super) fn offered(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    let drawn = cx.debug_bounds("edit-bar-quote").is_some();
    let menu = view.read_with(cx, |this, _| this.chrome_state().quotes);
    assert_eq!(drawn, menu, "the bar and the menu agree");
    drawn
}

#[gpui::test]
fn issue_1110_quote_puts_the_selected_rows_into_the_draft(cx: &mut TestAppContext) {
    let (view, cx, wire) = showing(cx, "quote", &[(5, "fix a"), (6, "fix b")]);
    drag(&view, cx, (0, 5), (4, 6));
    tap(cx, "edit-bar-quote");
    assert_draft(&view, cx, "> fix a\n> fix b\n\n");
    // Typing goes on below the quote, in the draft.
    cx.simulate_input("why?");
    assert_draft(&view, cx, "> fix a\n> fix b\n\nwhy?");
    assert_eq!(clipboard(cx).as_deref(), Some("old"));
    assert_eq!(writes(&view, cx), 0);
    assert_eq!(received(&view, cx, &wire), []);
}

#[gpui::test]
fn issue_691_quote_works_on_herdr_2_and_writes_nothing_there(cx: &mut TestAppContext) {
    let (view, cx, wire) = session(cx, "quote-core", 1200.);
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    drag_select(&view, cx);
    wire.try_iter().for_each(drop);
    tap(cx, "edit-bar-quote");
    let (text, caret) = draft(&view, cx);
    let lines: Vec<_> = text.split('\n').collect();
    assert_eq!(lines.len(), 5, "three rows, an empty line, the caret's");
    assert!(lines[..3].iter().all(|line| line.starts_with("> ")));
    assert!(
        text.contains("> row ") && text.ends_with("\n\n"),
        "{text:?}"
    );
    assert_eq!(caret, text.encode_utf16().count());
    for _ in 0..8 {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
    }
    assert_eq!(wire.try_iter().count(), 0);
    assert_eq!(clipboard(cx).as_deref(), Some("old"));
}

/// The demo's terminals are a Herdr 2 host like any other, for Compose too.
#[gpui::test]
fn issue_1110_quote_works_in_the_demo(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| this.start_demo(window, cx));
    });
    pump(&view, cx, "the demo's terminal", |this| {
        this.terminal.input.ready && this.terminal.live.surface.is_some()
    });
    view.update(cx, |this, cx| this.select_shown(cx));
    cx.run_until_parked();
    tap(cx, "edit-bar-quote");
    let (text, _) = draft(&view, cx);
    assert!(text.starts_with("> ") && text.ends_with("\n\n"), "{text:?}");
}

#[gpui::test]
fn issue_1110_quote_takes_blocks_words_and_lines_as_copy_does(cx: &mut TestAppContext) {
    let rows = [(5, "alpha beta gamma"), (6, "one   two  three")];
    for (host, span, press, want) in [
        ("block", ((6, 5), (9, 6)), (1, true), "> beta\n> two\n\n"),
        ("word", ((7, 5), (7, 5)), (2, false), "> beta\n\n"),
        (
            "line",
            ((7, 5), (7, 5)),
            (3, false),
            "> alpha beta gamma\n\n",
        ),
    ] {
        let (view, cx, _wire) = showing(cx, host, &rows);
        select(&view, cx, span, press);
        tap(cx, "edit-bar-quote");
        assert_draft(&view, cx, want);
    }
}

/// A row filled to the edge, wide characters, an empty row, the blanks of the
/// grid, and symbols that a hostile program put into cells.
#[gpui::test]
fn issue_1110_quote_has_the_rows_as_they_are_seen(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "quote-rows", &[(9, "end")]);
    let width = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.map_or(0, |surface| usize::from(surface.frame.width))
    });
    let full = "w".repeat(width);
    show(&view, cx, |surface| {
        write(surface, 5, full.split("").filter(|c| !c.is_empty()));
        write(surface, 6, ["日", " ", "本", " "]);
        write(surface, 8, ["a\u{202e}", "\u{2028}", "b\u{1b}"]);
    });
    drag(&view, cx, (0, 5), (20, 9));
    tap(cx, "edit-bar-quote");
    assert_draft(
        &view,
        cx,
        &format!("> {full}\n> 日本\n>\n> a\n> b\n> end\n\n"),
    );
}

#[gpui::test]
fn issue_691_quote_is_offered_only_for_a_selection_that_compose_can_take(cx: &mut TestAppContext) {
    let (view, cx, wire) = showing(cx, "quote-offer", &[(5, "done")]);
    assert!(!offered(&view, cx), "no selection");
    let at = cell(&view, cx, 1, 5);
    cx.simulate_click(at, Modifiers::none());
    ready(&view, cx);
    assert!(range(&view, cx).is_some(), "the tap's highlight");
    assert!(!offered(&view, cx), "a tap selects nothing");
    view.update(cx, |this, _| this.handoff.selection = None);
    view.update(cx, |this, _| this.toggle_selection());
    ready(&view, cx);
    assert!(!offered(&view, cx), "Select without a selection");
    assert!(cx.debug_bounds("edit-bar-copy").is_some(), "its bar");
    view.update(cx, |this, _| this.toggle_selection());

    drag(&view, cx, (0, 5), (3, 5));
    assert!(offered(&view, cx));
    // Nothing that covers the terminal leaves the item, or lets it act.
    cx.update(|window, cx| view.update(cx, |this, cx| this.begin_settings_modal(window, cx)));
    assert!(!offered(&view, cx), "under Settings");
    cx.update(|window, cx| view.update(cx, |this, cx| this.quote_selection(window, cx)));
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
    cx.update(|window, cx| view.update(cx, |this, cx| this.end_settings_modal(window, cx)));
    ready(&view, cx);

    drag(&view, cx, (0, 5), (3, 5));
    assert!(offered(&view, cx));
    assert_eq!(received(&view, cx, &wire), []);
    view.update(cx, |this, _| {
        this.terminal.link.reset();
        this.terminal.live.connected = false;
    });
    assert!(!offered(&view, cx), "disconnected");
}

#[gpui::test]
fn issue_1110_a_narrow_window_quotes_from_the_menu_and_keeps_cancel(cx: &mut TestAppContext) {
    let (view, cx, wire) = session(cx, "quote-narrow", 340.);
    cx.write_to_clipboard(ClipboardItem::new_string("old".into()));
    drag_select(&view, cx);
    wire.try_iter().for_each(drop);
    let bar = cx
        .debug_bounds("edit-bar")
        .unwrap_or_else(|| panic!("no bar"));
    let cancel = cx
        .debug_bounds("edit-bar-cancel")
        .unwrap_or_else(|| panic!("no Cancel"));
    assert!(cx.debug_bounds("edit-bar-quote").is_none());
    assert!(cancel.left() < bar.right(), "{cancel:?} in {bar:?}");
    view.update(cx, |this, cx| {
        this.shell.frame.overflow_open = true;
        cx.notify();
    });
    cx.run_until_parked();
    tap(cx, "shell-overflow-item-Quote");
    let (text, _) = draft(&view, cx);
    assert!(
        text.contains("> row ") && text.ends_with("\n\n"),
        "{text:?}"
    );
    assert_eq!(clipboard(cx).as_deref(), Some("old"));
    assert_eq!(wire.try_iter().count(), 0);
}
