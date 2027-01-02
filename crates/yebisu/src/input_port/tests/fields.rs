//! The one text field, in the sheet that has it first: Add host.
use super::support::{Desk, press_keys, terminal};
use crate::{
    app::Smoke,
    input_port::world::field::{HOST, HOST_NAME, SMOKE},
    setup::Reply,
    shell::add_host::SheetMode,
};
use gpui::{ClipboardItem, EntityInputHandler, TestAppContext, point, px};

const FIELD: &str = "target-field";

/// Add host over a connected terminal; its field has the cursor.
pub(super) fn add_host(cx: &mut TestAppContext) -> Desk<'_> {
    let mut desk = terminal(cx);
    desk.update(|this, _, cx| {
        this.setup.busy = false;
        this.open_hosts(cx);
        this.hosts_open_add(SheetMode::Add, "", cx);
        this.setup.busy = false;
    });
    desk
}

fn host(desk: &mut Desk<'_>) -> String {
    desk.update(|this, _, _| this.host_text().to_owned())
}

#[gpui::test]
fn every_way_to_type_reaches_the_field_once_and_not_the_terminal(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    assert!(desk.accepts(), "the field has the cursor when it opens");
    desk.press("q");
    desk.insert("a@");
    desk.mark("さ");
    desk.mark("さば");
    assert_eq!(host(&mut desk), "qa@さば", "marked text shows");
    desk.insert("鯖");
    desk.press("left");
    desk.press("backspace");
    desk.press("X");
    assert_eq!(host(&mut desk), "qaX鯖");
    desk.press("shift-left");
    desk.press("shift-left");
    desk.press("cmd-x");
    desk.press("cmd-a");
    desk.press("right");
    desk.press("cmd-v");
    assert_eq!(host(&mut desk), "q鯖aX");
    assert_eq!(desk.received(), [""; 0]);
}

#[gpui::test]
fn a_paste_is_one_line_and_says_when_it_is_refused(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    let paste = |desk: &mut Desk<'_>, text: &str| {
        desk.cx
            .write_to_clipboard(ClipboardItem::new_string(text.into()));
        desk.press("cmd-v");
    };
    paste(&mut desk, "me@box\n");
    assert_eq!(host(&mut desk), "me@box");
    assert_eq!(desk.notice(), None);
    paste(&mut desk, "two\nlines");
    assert_eq!(host(&mut desk), "me@box");
    assert!(desk.notice().is_some());
}

#[gpui::test]
fn a_tap_places_the_caret_where_the_text_is_drawn(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    desk.insert("deploy@build-3");
    let drawn = desk
        .cx
        .debug_bounds(FIELD)
        .unwrap_or_else(|| panic!("field"));
    let at = |desk: &mut Desk<'_>, offset: usize| {
        desk.update(|this, window, cx| {
            this.bounds_for_range(offset..offset, drawn, window, cx)
                .unwrap_or_else(|| panic!("no bounds at {offset}"))
        })
    };
    let (start, sixth) = (at(&mut desk, 0), at(&mut desk, 6));
    assert!(drawn.contains(&start.origin) && sixth.origin.x > start.origin.x);
    desk.click(point(sixth.origin.x + px(1.), drawn.center().y));
    let caret = desk.update(|this, window, cx| {
        this.selected_text_range(false, window, cx)
            .map(|selection| selection.range)
    });
    assert_eq!(caret, Some(6..6));
    desk.press("s");
    assert_eq!(host(&mut desk), "deploys@build-3");
    // The candidate window stands under the marked text.
    desk.mark("ん");
    let marked = at(&mut desk, 7);
    assert!(marked.origin.x > at(&mut desk, 6).origin.x);
}

/// Each half of the last letter is the side of it that the caret goes to, as
/// with every other letter. All of it was the end of the text.
#[gpui::test]
fn a_tap_before_the_last_letter_puts_the_caret_there(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    desk.insert("me@boxm");
    let drawn = desk
        .cx
        .debug_bounds(FIELD)
        .unwrap_or_else(|| panic!("field"));
    let (start, end) = desk.update(|this, window, cx| {
        let mut left = |offset: usize| {
            this.bounds_for_range(offset..offset, drawn, window, cx)
                .unwrap_or_else(|| panic!("no bounds at {offset}"))
                .left()
        };
        (left(6), left(7))
    });
    for (part, caret) in [(0.2, 6), (0.8, 7)] {
        desk.click(point(start + (end - start) * part, drawn.center().y));
        let at = desk.update(|this, window, cx| {
            this.selected_text_range(false, window, cx)
                .map(|selection| selection.range)
        });
        assert_eq!(at, Some(caret..caret), "a finger at {part} of it");
    }
}

#[gpui::test]
fn a_composition_stays_in_its_field_when_the_sheet_loses_the_cursor(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    desk.mark("ほ");
    desk.uikit_holds("ほ"); // it ends the composition too
    desk.press("cmd-,");
    desk.press("escape");
    assert_eq!(host(&mut desk), "ほ");
    desk.press("s");
    assert_eq!(host(&mut desk), "ほs");
    let marked = desk.update(|this, _, _| {
        this.input_port
            .core
            .field(HOST)
            .and_then(yebisu_input::Document::marked)
    });
    assert_eq!(marked, None);
    assert_eq!(desk.received(), [""; 0]);
}

/// A saved host is read after the window is drawn, and may come late: it is
/// the Host field's and changes no other field.
#[gpui::test]
fn a_host_that_loads_late_changes_only_its_own_field(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (_, wire) = std::sync::mpsc::channel();
    let mut desk = Desk::new(view, cx, wire);
    let loaded = |host: &str| Ok(Reply::Loaded(host.into(), "pin".into()));
    desk.update(|this, _, cx| {
        this.apply_setup_result(loaded("user@saved"), cx);
        this.smoke_mode = true;
    });
    desk.update(|this, window, cx| this.focus_field(SMOKE, window, cx));
    desk.insert("typed");
    desk.update(|this, _, cx| this.apply_setup_result(loaded("user@late"), cx));
    let smoke = desk.update(|this, _, _| this.field_text(SMOKE).map(str::to_owned));
    assert_eq!(smoke.as_deref(), Some("typed"));
    assert_eq!(host(&mut desk), "user@late");
}

/// The input source can still have what it typed into a text that the app
/// replaced, as with the button that empties the search. UIKit is told at
/// once, and what is typed from then on counts.
#[gpui::test]
fn typing_goes_on_after_the_app_replaced_the_text(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    desk.insert("ab");
    desk.update(|this, _, cx| this.set_host_text("", cx));
    desk.cx.run_until_parked();
    desk.insert("x");
    assert_eq!(host(&mut desk), "x");
}

/// Until the block ran UIKit has the document of the field that was left. Its
/// candidates go to the cursor that is drawn.
#[gpui::test]
fn candidates_follow_the_cursor_to_the_next_field(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    desk.mark("ほ");
    desk.uikit_holds("ほ");
    desk.update(|this, window, cx| {
        let at = |this: &mut Smoke, window: &mut gpui::Window, cx: &mut gpui::Context<Smoke>| {
            this.bounds_for_range(0..1, gpui::Bounds::default(), window, cx)
        };
        let host = at(this, window, cx);
        assert!(host.is_some());
        this.focus_field(HOST_NAME, window, cx);
        assert_eq!(this.marked_text_range(window, cx), Some(0..1), "too late");
        let name = at(this, window, cx);
        let caret = this
            .input_port
            .painted
            .get(&HOST_NAME)
            .map(|field| field.caret());
        assert!(name.is_some() && name == caret && name != host, "{name:?}");
    });
    assert_eq!(host(&mut desk), "ほ");
}

/// An accent is drawn in the field at the caret, and is no part of its text.
#[gpui::test]
fn an_accent_is_drawn_at_the_caret_of_its_field(cx: &mut TestAppContext) {
    let mut desk = add_host(cx);
    let drawn = |desk: &mut Desk<'_>| {
        desk.update(|this, _, _| {
            let painted = this.input_port.painted.get(&HOST);
            painted.map(|field| field.drawn().to_owned())
        })
    };
    let caret_after = |desk: &mut Desk<'_>, offset: usize| {
        desk.update(|this, window, cx| {
            this.bounds_for_range(offset..offset, gpui::Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("no bounds at {offset}"))
                .left()
        })
    };
    desk.insert("cafs");
    let plain = caret_after(&mut desk, 4);
    desk.press("left");
    desk.dead_key("´");
    assert_eq!(drawn(&mut desk).as_deref(), Some("caf´s"));
    assert_eq!(host(&mut desk), "cafs");
    assert_eq!(
        desk.update(|this, window, cx| this.marked_text_range(window, cx)),
        None
    );
    assert!(
        caret_after(&mut desk, 4) > plain,
        "the text behind it moves on"
    );
    desk.press_with_text("e", "é");
    assert_eq!(host(&mut desk), "cafés");
    assert_eq!(drawn(&mut desk).as_deref(), Some("cafés"));
    desk.dead_key("´");
    // The field keeps it when it loses the cursor to a key.
    press_keys(&desk.view, desk.cx, "cmd-, escape");
    assert_eq!(host(&mut desk), "café´s");
}
