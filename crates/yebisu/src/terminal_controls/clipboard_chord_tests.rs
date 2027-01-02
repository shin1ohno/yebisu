//! Control-Shift-C and Control-Insert on a selection and without one.
use crate::handoff_view::touch_selection_fixture::{
    cell, clipboard, connected, range, ready, received, selected, writes,
};
use gpui::{ClipboardItem, KeyDownEvent, Keystroke, Modifiers, MouseButton, TestAppContext};
use sheprd_client::protocol::{ClientKeyCode, ClientPaneInputEvent};

#[gpui::test]
fn issue_1502_pc_copy_chords_copy_a_selection(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, "pc-copy");
    let (from, to) = (cell(&view, cx, 1, 7), cell(&view, cx, 4, 7));
    for (chord, copies) in [("ctrl-shift-c", 1), ("ctrl-insert", 2)] {
        cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
        cx.simulate_mouse_move(from, None, Modifiers::none());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        cx.simulate_keystrokes(chord);
        assert_eq!(clipboard(cx), selected(&view, cx), "{chord}");
        assert_eq!(clipboard(cx).as_deref(), Some("ANSI"), "{chord}");
        assert_eq!(writes(&view, cx), copies, "{chord}");
        assert!(
            range(&view, cx).is_some(),
            "{chord}: as Command-C leaves it"
        );
    }
    assert_eq!(received(&view, cx, &wire), [], "the program got a copy key");
}

#[gpui::test]
fn issue_1502_without_a_selection_the_chords_are_the_programs(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, "pc-copy-none");
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    // A tap leaves one highlighted cell, which is no selection.
    let at = cell(&view, cx, 1, 7);
    cx.simulate_click(at, Modifiers::none());
    for chord in ["ctrl-shift-c", "ctrl-insert"] {
        ready(&view, cx);
        cx.simulate_keystrokes(chord);
    }
    ready(&view, cx);
    let codes: Vec<_> = received(&view, cx, &wire)
        .into_iter()
        .map(|event| match event {
            ClientPaneInputEvent::Key {
                code, modifiers, ..
            } => (code, modifiers),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(
        codes,
        [(ClientKeyCode::Char('c'), 3), (ClientKeyCode::Insert, 2)]
    );
    assert_eq!(clipboard(cx).as_deref(), Some("before"));
    assert_eq!(writes(&view, cx), 0);
}

/// Only the PC chords are Copy, only for text, and once for each press.
#[gpui::test]
fn issue_1502_control_c_a_blank_and_a_held_chord_copy_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, "pc-copy-other");
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    let select = |cx: &mut gpui::VisualTestContext, row| {
        ready(&view, cx);
        let (from, to) = (cell(&view, cx, 1, row), cell(&view, cx, 4, row));
        cx.simulate_mouse_move(from, None, Modifiers::none());
        cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
        cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
        ready(&view, cx);
    };
    // Row 7 has text, row 20 none.
    for (row, chord) in [(7, "ctrl-c"), (20, "ctrl-insert")] {
        select(cx, row);
        cx.simulate_keystrokes(chord);
        assert_eq!(clipboard(cx).as_deref(), Some("before"), "{chord}");
        ready(&view, cx);
        view.update(cx, |this, _| this.flush_terminal());
        let sent = received(&view, cx, &wire);
        assert!(
            matches!(sent.as_slice(), [ClientPaneInputEvent::Key { .. }, ..]),
            "{chord}: {sent:?}"
        );
    }
    // A highlight that does not pause typing lets a repeat through to the
    // program, where Control-Shift-C is an interrupt.
    select(cx, 7);
    view.update(cx, |this, _| this.handoff.passive_highlight = true);
    let keystroke = Keystroke::parse("ctrl-shift-c").unwrap_or_else(|e| panic!("key: {e}"));
    for is_held in [false, true, true] {
        ready(&view, cx);
        cx.simulate_event(KeyDownEvent {
            keystroke: keystroke.clone(),
            is_held,
            prefer_character_input: false,
        });
    }
    ready(&view, cx);
    view.update(cx, |this, _| this.flush_terminal());
    assert_eq!(clipboard(cx).as_deref(), Some("ANSI"));
    assert_eq!(writes(&view, cx), 1);
    assert_eq!(received(&view, cx, &wire), []);
}
