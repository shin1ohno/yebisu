//! A double press and drag with Option: cell by cell, as every double press
//! dragged before words were taken whole. Through GPUI's mouse dispatch.
use super::tests::{OPTION, PLAIN, showing};
use crate::{
    app::Smoke,
    handoff_view::touch_selection_fixture::{Wire, cell, clipboard, range, ready, received},
    settings_pages::gestures::GESTURES,
};
use gpui::{
    Entity, Modifiers, MouseButton, MouseDownEvent, MouseUpEvent, TestAppContext, VisualTestContext,
};

const LINE: &str = "see localhost:3000 now";

/// Presses `clicks` times at `from` and drags the last press over `path`.
fn drag(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    clicks: usize,
    from: (u16, u16),
    path: &[(u16, u16)],
    modifiers: Modifiers,
) {
    let mut at = cell(view, cx, from.0, from.1);
    cx.simulate_mouse_move(at, None, modifiers);
    for click_count in 1..=clicks {
        cx.simulate_event(MouseDownEvent {
            button: MouseButton::Left,
            position: at,
            modifiers,
            click_count,
            first_mouse: false,
        });
        if click_count == clicks {
            for to in path {
                at = cell(view, cx, to.0, to.1);
                cx.simulate_mouse_move(at, Some(MouseButton::Left), modifiers);
            }
        }
        cx.simulate_event(MouseUpEvent {
            button: MouseButton::Left,
            position: at,
            modifiers,
            click_count,
        });
        ready(view, cx);
    }
}

fn copied(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("before".into()));
    view.update(cx, |this, cx| this.copy_selection(cx));
    clipboard(cx).filter(|text| text != "before")
}

fn opened<'a>(
    cx: &'a mut TestAppContext,
    host: &str,
    drag_select: bool,
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = showing(cx, host, &[(5, LINE), (6, "second row")]);
    view.update(cx, |this, _| this.handoff.drag_select = drag_select);
    received(&view, cx, &wire);
    (view, cx, wire)
}

#[gpui::test]
fn a_double_press_with_option_selects_from_inside_a_word(cx: &mut TestAppContext) {
    for (host, drag_select) in [("loose-double", false), ("loose-drag", true)] {
        let (view, cx, wire) = opened(cx, host, drag_select);
        // From the h of localhost.
        for (path, text) in [
            (&[(16, 5)][..], "host:300"),
            (&[(6, 5)], "calh"),
            (&[(9, 5), (9, 5), (12, 5)], "host"),
            // Out of the cell and back: that character.
            (&[(12, 5), (9, 5)], "h"),
            (&[(3, 6)], "host:3000 now\nseco"),
        ] {
            drag(&view, cx, 2, (9, 5), path, OPTION);
            let copied = copied(&view, cx).unwrap_or_default();
            // Copy keeps the blanks up to the pane's edge.
            let rows: Vec<_> = copied.lines().map(str::trim_end).collect();
            assert_eq!(rows.join("\n"), text, "{host} {path:?}");
        }
        // Without Option it is whole words, as it has been since.
        drag(&view, cx, 2, (9, 5), &[(16, 5)], PLAIN);
        assert_eq!(copied(&view, cx).as_deref(), Some("localhost:3000"));
        drag(&view, cx, 2, (9, 5), &[(20, 5)], PLAIN);
        assert_eq!(copied(&view, cx).as_deref(), Some("localhost:3000 now"));
        ready(&view, cx);
        assert_eq!(received(&view, cx, &wire), [], "{host}: a key was sent");
    }
}

/// No drag, or one that stays in its cell: the word, as without Option.
#[gpui::test]
fn a_double_click_with_option_takes_the_word(cx: &mut TestAppContext) {
    let (view, cx, _wire) = opened(cx, "loose-still", false);
    for path in [&[][..], &[(9, 5)]] {
        drag(&view, cx, 2, (9, 5), path, OPTION);
        assert_eq!(copied(&view, cx).as_deref(), Some("localhost:3000"));
    }
    drag(&view, cx, 3, (9, 5), &[(12, 5)], OPTION);
    assert_eq!(copied(&view, cx).as_deref(), Some(LINE), "a triple press");
}

/// One press with Option is still a block with a drag and a caret move
/// without one.
#[gpui::test]
fn one_press_with_option_is_what_it_was(cx: &mut TestAppContext) {
    let (view, cx, wire) = opened(cx, "loose-block", true);
    drag(&view, cx, 1, (4, 5), &[(6, 6)], OPTION);
    assert_eq!(copied(&view, cx).as_deref(), Some("loc\nnd"));
    // The double press right after it starts anew.
    drag(&view, cx, 2, (9, 5), &[(12, 5)], OPTION);
    assert_eq!(copied(&view, cx).as_deref(), Some("host"));
    view.update(cx, |this, _| this.end_selection());
    ready(&view, cx);
    assert_eq!(received(&view, cx, &wire), []);

    let (view, cx, wire) = opened(cx, "loose-click", false);
    drag(&view, cx, 1, (4, 5), &[(6, 6)], OPTION);
    assert_eq!(range(&view, cx), None, "Start: Double tap, one press");
    super::tests::show(&view, cx, |surface| {
        surface.frame.cursor = Some(sheprd_client::protocol::CursorState {
            x: 0,
            y: 5,
            visible: true,
            shape: 1,
        });
    });
    drag(&view, cx, 1, (4, 5), &[], OPTION);
    view.update(cx, |this, _| this.flush_terminal());
    assert_eq!(received(&view, cx, &wire).len(), 4, "four presses of Right");
}

#[test]
fn the_gestures_list_tells_of_it() {
    let rows = GESTURES.iter();
    let named = rows.filter(|row| row.handled_in == "terminal_view/selection_shape.rs");
    let named: Vec<_> = named.map(|row| row.gesture).collect();
    assert_eq!(named, ["Double-click and drag with Option held"]);
}
