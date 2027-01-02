//! Opening the panel: how it is presented and where, the refusals, and what
//! the terminal keeps of what was typed before (issue AC1, AC2, AC12, AC13).
use super::*;
use crate::shell::search::{Presentation, view::panel_bounds};
use gpui::{Bounds, Pixels};

fn presented(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Presentation {
    view.read_with(cx, |this, _| {
        let session = this.shell.search.session.as_ref();
        session.unwrap_or_else(|| panic!("no panel")).presentation
    })
}

fn open_at(width: f32, cx: &mut TestAppContext) -> Presentation {
    let (view, _receipts, cx) = terminal_at(cx, "A", width);
    view.update_in(cx, |this, window, cx| {
        let anchor = this.search_anchor(point(px(10.), px(10.)));
        this.open_sidebar_search(anchor, window, cx);
    });
    cx.run_until_parked();
    presented(&view, cx)
}

/// Below 352 pt of usable width the panel is a sheet, at 352 pt and up a
/// popover (the host has no safe area).
#[gpui::test]
fn open_presentation_follows_the_compact_width(cx: &mut TestAppContext) {
    assert_eq!(open_at(351., cx), Presentation::Sheet);
    assert_eq!(open_at(352., cx), Presentation::Popover);
    assert_eq!(open_at(1200., cx), Presentation::Popover);
}

/// The kept filter is the field's text, with the caret behind it.
#[gpui::test]
fn it_opens_with_the_kept_filter(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    view.update(cx, |this, cx| {
        this.set_sidebar_filter("rep");
        cx.notify();
    });
    cx.run_until_parked();
    opened(&view, cx);
    type_text(&view, cx, "o");
    assert_eq!(filter(&view, cx), "repo");
    for part in ["search-cancel", "search-field", "search-status"] {
        assert!(cx.debug_bounds(part).is_some(), "{part} is not drawn");
    }
}

fn anchor(x: f32, y: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(44.), px(44.)))
}

/// Over the magnifier, inside the window and above the keyboard.
#[gpui::test]
fn the_popover_is_over_the_magnifier(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx);
    let magnifier = cx
        .debug_bounds("sidebar-search")
        .unwrap_or_else(|| panic!("magnifier"));
    let panel = cx
        .debug_bounds("search-panel")
        .unwrap_or_else(|| panic!("panel"));
    assert_eq!(panel.size, size(px(360.), px(560.)));
    assert!(panel.contains(&magnifier.center()), "{panel:?}");

    let usable = (0., 24., 1366., 502.);
    let above_keyboard = panel_bounds(Presentation::Popover, anchor(800., 40.), usable);
    assert_eq!(above_keyboard.center().x, px(822.));
    assert!(above_keyboard.top() >= px(24.) && above_keyboard.bottom() <= px(526.));
    let edge = panel_bounds(Presentation::Popover, anchor(1350., 900.), usable);
    assert!(edge.right() <= px(1366.) && edge.bottom() <= px(526.));
    let sheet = panel_bounds(Presentation::Sheet, anchor(0., 0.), (0., 24., 340., 500.));
    assert_eq!((sheet.left(), sheet.right()), (px(0.), px(340.)));
    assert_eq!(sheet.bottom(), px(524.));
}

/// The compact layout's panel header has the magnifier too.
#[gpui::test]
fn open_from_the_compact_header(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal_at(cx, "A", 340.);
    tap(cx, "shell-compact-menu");
    assert!(
        cx.debug_bounds("shell-compact-sidebar").is_some(),
        "fixture: the compact sidebar panel is open"
    );
    opened(&view, cx);
    assert_eq!(presented(&view, cx), Presentation::Sheet);
}

fn refused(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str, reason: &str) {
    view.update(cx, |this, _| this.terminal.live.status.clear());
    view.update_in(cx, |this, window, cx| {
        this.open_sidebar_search(this.search_anchor(point(px(1.), px(1.))), window, cx);
    });
    cx.run_until_parked();
    assert!(!is_open(view, cx), "{name}: the panel opened");
    assert_eq!(
        status(view, cx),
        reason,
        "{name}: no reason in the status line"
    );
}

/// Over Settings, Hosts or New space the panel does not open, and the status
/// line says why.
#[gpui::test]
fn open_refused_over_sheets(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    view.update(cx, |this, _| this.settings_modal = true);
    refused(&view, cx, "settings", "Close the sheet first");
    view.update(cx, |this, _| {
        this.settings_modal = false;
        this.shell.hosts_sheet.open_list();
        this.shell.hosts_sheet.over_terminal = true;
        assert!(
            this.hosts_sheet_modal(),
            "fixture: Hosts covers the terminal"
        );
    });
    refused(&view, cx, "hosts", "Close the sheet first");
    view.update(cx, |this, cx| {
        this.shell.hosts_sheet = Default::default();
        this.open_new_space(cx);
        assert!(this.new_space_open(), "fixture: New space is open");
    });
    refused(&view, cx, "new space", "Close the sheet first");
}

/// Find has its own field: the panel does not open over it.
#[gpui::test]
fn open_refused_over_find(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (client, _receipts) =
        crate::find::peer::connect_quiet(false).unwrap_or_else(|e| panic!("find peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("F");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    wait(
        &view,
        cx,
        "the Find-capable peer did not become ready",
        |this| crate::find_view::available(&this.terminal),
    );
    view.update_in(cx, |this, window, cx| this.open_find(window, cx));
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |this, _| this.find.is_some()),
        "fixture: Find is open"
    );
    refused(&view, cx, "find", "Close Find first");
}

/// Opening it once more keeps the panel and what is typed in it.
#[gpui::test]
fn a_second_opening_changes_nothing(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "rep");
    view.update_in(cx, |this, window, cx| {
        this.open_sidebar_search(this.search_anchor(point(px(1.), px(1.))), window, cx);
    });
    type_text(&view, cx, "o");
    assert_eq!(filter(&view, cx), "repo");
}

/// A composition the terminal held when the panel opened is the terminal's:
/// it arrives there once, and the panel starts without it.
#[gpui::test]
fn a_composition_stays_with_the_terminal(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    mark_text(&view, cx, "にほ");
    assert!(
        view.read_with(cx, |this, _| this.composing_at_terminal()),
        "fixture: the terminal holds a composition"
    );
    view.update_in(cx, |this, window, cx| {
        let anchor = this.search_anchor(point(px(1.), px(1.)));
        this.open_sidebar_search(anchor, window, cx);
        // UIKit still says the end of it, before it hears of the change.
        this.replace_text_in_range(None, "にほ", window, cx);
    });
    cx.run_until_parked();
    assert!(is_open(&view, cx), "fixture: the panel is open");
    assert_eq!(filter(&view, cx), "", "it reached the panel's field");
    assert_eq!(
        sent(&view, &receipts, cx),
        ["w1:p1: TextCommit(\"にほ\")"],
        "the composition was lost, or came twice"
    );
    tap(cx, "search-cancel");
    typed_once(&view, &receipts, cx, "w1:p1", "z");
}

fn start_paste(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string(text.into()));
    view.update_in(cx, |this, _, cx| this.start_paste(false, cx));
    cx.run_until_parked();
}

fn pastes(events: &[String]) -> usize {
    events.iter().filter(|e| e.contains("Paste(")).count()
}

/// A Paste asked for at the terminal is the terminal's, whatever opened
/// while it was prepared.
#[gpui::test]
fn a_paste_prepared_before_the_open_arrives_once(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    let (gate, publication) = crate::handoff::AsyncPublicationGate::new();
    view.update(cx, |this, _| {
        this.input_port.pastes.publication_gate = Some(gate);
    });
    start_paste(&view, cx, "prepared-before-open");
    wait(&view, cx, "the Paste is being prepared", |this| {
        this.input_port.pastes.running == 1
    });
    opened(&view, cx);
    publication.release();
    wait(&view, cx, "the Paste worker did not finish", |this| {
        this.input_port.pastes.running == 0
    });
    assert_eq!(pastes(&sent(&view, &receipts, cx)), 1);
    assert_eq!(filter(&view, cx), "");
}

/// A terminal Paste asked for while the panel is up has no terminal to go to.
#[gpui::test]
fn paste_started_while_open_sends_nothing(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    start_paste(&view, cx, "while-open");
    assert_eq!(
        view.read_with(cx, |this, _| this.input_port.pastes.running),
        0
    );
    assert_eq!(
        pastes(&sent(&view, &receipts, cx)),
        0,
        "a Paste reached the terminal"
    );
}

/// A Paste that went out before the panel opened arrives once, and neither
/// the open nor the close sends it again.
#[gpui::test]
fn paste_sent_before_open_once(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    start_paste(&view, cx, "sent-before-open");
    // It waits in the core while the terminal is drawn at a new size.
    wait(&view, cx, "the Paste did not go out", |this| {
        this.input_port.core.is_idle() && this.input_port.pastes.running == 0
    });
    let before = sent(&view, &receipts, cx);
    assert_eq!(
        pastes(&before),
        1,
        "fixture: the Paste was sent: {before:?}"
    );
    opened(&view, cx);
    tap(cx, "search-cancel");
    assert_eq!(
        pastes(&sent(&view, &receipts, cx)),
        0,
        "the Paste was sent again"
    );
}
