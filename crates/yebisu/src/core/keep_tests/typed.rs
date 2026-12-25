//! What a person sends in the app reaches a tab that has the computer's size.
use super::*;
use crate::shell::key_band::tests::press_row_key;
use gpui::{ClipboardEntry, ClipboardItem, EntityInputHandler as _};

const MOUSE: &str = "\x1b[?1000h\x1b[?1006h";

/// The app on a tab of the computer's size whose program set `modes`, with
/// the terminal focused, and what the program is sent.
fn watched<'a>(
    name: &'static str,
    modes: &str,
    cx: &'a mut TestAppContext,
) -> (Host, Entity<Smoke>, Wire, &'a mut VisualTestContext) {
    rule(name).store(true, Ordering::Release);
    let host = host().unwrap_or_else(|e| panic!("host: {e}"));
    host.viewers().set_modes("t1", modes);
    let (view, wire, cx) = stale::window(&host, name, cx);
    cx.update(|window, _| window.activate_window());
    poll(&view, cx, "the computer's tab", |this| {
        frame(this) == Some(THERE) && this.terminal.live.watching && this.terminal.size.is_some()
    });
    if modes.contains(MOUSE) {
        host.history().deliver_fixture("t1", modes.as_bytes());
        poll(&view, cx, "mouse reporting", |this| {
            let surface = this.terminal.live.surface.as_ref();
            surface.is_some_and(|surface| surface.panes.iter().any(|pane| pane.mouse_reporting))
        });
    }
    view.update_in(cx, |this, window, cx| {
        this.terminal_focus.focus(window, cx);
        this.terminal.input.fresh_gesture();
    });
    (host, view, wire, cx)
}

/// Polls the app until the program was sent as many bytes as `sent` has, and
/// for a moment longer, and requires exactly `sent`.
fn arrives(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire, sent: &str) {
    let mut bytes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut quiet = 0;
    while quiet < 40 && Instant::now() < deadline {
        cx.executor().advance_clock(Duration::from_millis(33));
        poll(view, cx, "a pass", |_| true);
        std::thread::sleep(Duration::from_millis(5));
        bytes.extend(wire.try_iter().flat_map(|(_, bytes)| bytes));
        quiet += usize::from(bytes.len() >= sent.len());
    }
    assert_eq!(String::from_utf8_lossy(&bytes), sent);
}

fn takes_the_size(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    poll(view, cx, "this iPad's size", |this| {
        let own = this.terminal.size.map(|size| size.surface_size);
        !this.terminal.live.watching && frame(this) == own.map(|own| (own.cols, own.rows))
    });
}

/// The frame drawn is not the one this iPad would ask for, and the first key
/// still arrives, once, and takes the size.
#[gpui::test]
fn issue_1974_the_first_key_typed_in_the_app_takes_the_size(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-key", "", cx);
    cx.simulate_keystrokes("a b enter");
    arrives(&view, cx, &wire, "ab\r");
    takes_the_size(&view, cx);
}

#[gpui::test]
fn issue_1974_a_word_of_an_input_method_arrives(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-ime", "", cx);
    view.update_in(cx, |this, window, cx| {
        this.replace_and_mark_text_in_range(None, "にほん", None, window, cx);
        this.replace_text_in_range(None, "日本", window, cx);
        // Dictation commits without marking anything first.
        this.replace_text_in_range(None, "said", window, cx);
    });
    arrives(&view, cx, &wire, "日本said");
    takes_the_size(&view, cx);
}

#[gpui::test]
fn issue_1974_a_paste_arrives(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-paste", "\x1b[?2004h", cx);
    cx.write_to_clipboard(ClipboardItem::new_string("pasted".into()));
    view.update(cx, |this, cx| this.start_paste(false, cx));
    arrives(&view, cx, &wire, "\x1b[200~pasted\x1b[201~");
    takes_the_size(&view, cx);
}

#[gpui::test]
fn issue_1974_a_pasted_picture_arrives(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-picture", "", cx);
    let picture = gpui::Image::from_bytes(gpui::ImageFormat::Png, crate::core::image_tests::png());
    cx.write_to_clipboard(ClipboardItem {
        entries: vec![ClipboardEntry::Image(picture)],
    });
    view.update(cx, |this, cx| this.start_paste(false, cx));
    let mut bytes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while bytes.is_empty() && Instant::now() < deadline {
        cx.executor().advance_clock(Duration::from_millis(33));
        poll(&view, cx, "a pass", |_| true);
        bytes.extend(wire.try_iter().flat_map(|(_, bytes)| bytes));
    }
    assert!(!bytes.is_empty(), "the path of the picture is typed");
    takes_the_size(&view, cx);
}

#[gpui::test]
fn issue_1974_a_key_of_the_key_bar_arrives(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-bar", "", cx);
    press_row_key(&view, cx, "tab");
    arrives(&view, cx, &wire, "\t");
    takes_the_size(&view, cx);
}

#[gpui::test]
fn issue_1974_a_message_of_the_compose_sheet_arrives(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-compose", "\x1b[?2004h", cx);
    view.update_in(cx, |this, window, cx| this.open_compose(window, cx));
    poll(&view, cx, "the sheet", |this| this.compose_open());
    let field = view.read_with(cx, |this, _| this.compose_field());
    let field = field.unwrap_or_else(|| panic!("the sheet is closed"));
    field.update_in(cx, |field, window, cx| {
        field.replace_text_in_range(None, "message", window, cx);
        field.send(window, cx);
    });
    let sent = if field.read_with(cx, |field, _| field.composer().view().press_return) {
        "\x1b[200~message\x1b[201~\r"
    } else {
        "\x1b[200~message\x1b[201~"
    };
    arrives(&view, cx, &wire, sent);
    takes_the_size(&view, cx);
}

/// A program that reads the mouse gets keys like any other.
#[gpui::test]
fn issue_1974_a_key_for_a_program_that_reads_the_mouse_arrives(cx: &mut TestAppContext) {
    let (_host, view, wire, cx) = watched("typed-mouse", MOUSE, cx);
    cx.simulate_keystrokes("a");
    arrives(&view, cx, &wire, "a");
    takes_the_size(&view, cx);
}

/// A wheel turn over it is sent too, and leaves the computer's size alone.
#[gpui::test]
fn issue_1974_a_wheel_turn_in_the_app_arrives_and_keeps_the_size(cx: &mut TestAppContext) {
    let (host, view, wire, cx) = watched("typed-wheel", MOUSE, cx);
    let (at, row) = view.read_with(cx, |this, _| {
        let geometry = &this.terminal.geometry;
        (geometry.canvas_bounds().center(), geometry.cell_height)
    });
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(row * 3.))),
        modifiers: gpui::Modifiers::none(),
        touch_phase: TouchPhase::Started,
        source: gpui::ScrollSource::Touch,
    });
    let mut bytes = Vec::new();
    let deadline = Instant::now() + Duration::from_secs(10);
    while bytes.is_empty() && Instant::now() < deadline {
        poll(&view, cx, "a pass", |_| true);
        bytes.extend(wire.try_iter().flat_map(|(_, bytes)| bytes));
    }
    assert!(bytes.starts_with(b"\x1b[<64;"), "{bytes:?}");
    assert_eq!(host.viewers().size("t1"), Some(THERE));
    assert!(view.read_with(cx, |this, _| this.terminal.live.watching));
}
