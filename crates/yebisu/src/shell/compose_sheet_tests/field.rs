//! The message field: marked text, the caret where it is drawn, the keys of a
//! hardware keyboard, taps.
use super::*;
use gpui::{Bounds, Pixels};

const LONG: &str = "この長い日本語の文は、シートの幅では一行に入らないので、必ず何行かに折り返されます。さらに続けて、もう少し長く書いておきます。これで三行目まで届くはずです。念のために、同じことをもう一度だけ書いておくと、行はさらに一つ増えて四行になります。";

#[gpui::test]
fn issue_2090_marked_text_survives_terminal_frames_and_commits_once(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let field = open(&view, cx);
    for marked in ["に", "にほ", "にほん"] {
        mark(&view, cx, marked);
        // A new terminal frame and a redraw.
        for _ in 0..3 {
            tick(&view, cx);
        }
        cx.update(|window, _| window.refresh());
        cx.run_until_parked();
        let (shown, range) = cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                let range = field.marked_text_range(window, cx);
                (field.composer().editor().text().to_owned(), range)
            })
        });
        assert_eq!(shown, marked);
        assert_eq!(range, Some(0..marked.encode_utf16().count()));
        // Return belongs to the IME while it composes.
        assert!(!view.read_with(cx, |this, _| this.shell.compose.desk.sending().is_some()));
    }
    type_text(&view, cx, "日本");
    assert_eq!(text(&view, cx), "日本");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            assert_eq!(field.marked_text_range(window, cx), None)
        })
    });
    assert_eq!(peer.received(&view, cx), [""; 0], "nothing before Send");
}

fn bounds(
    cx: &mut gpui::VisualTestContext,
    field: &Entity<ComposeField>,
    range: std::ops::Range<usize>,
) -> Bounds<Pixels> {
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field
                .bounds_for_range(range, Bounds::default(), window, cx)
                .unwrap_or_else(|| panic!("not painted"))
        })
    })
}

#[gpui::test]
fn the_candidate_window_is_where_wrapped_japanese_is_drawn(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    let long = LONG.repeat(3);
    type_text(&view, cx, &long);
    mark(&view, cx, "へんかん");
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let end = long.encode_utf16().count();
    let first = bounds(cx, &field, 0..1);
    let marked = bounds(cx, &field, end..end + 4);
    let caret = bounds(cx, &field, end..end);
    let text_box = cx
        .debug_bounds("compose-text")
        .unwrap_or_else(|| panic!("no field"));
    assert!(
        marked.top() >= first.top() + px(44.),
        "it is on row 3 or later"
    );
    assert_eq!(marked.origin, caret.origin);
    assert_eq!(marked.intersect(&text_box), marked, "inside the field");
    // A tap on a character finds the character that UIKit is told is there.
    for at in [0, 5, end / 2, end - 1] {
        let glyph = bounds(cx, &field, at..at + 1);
        let found = cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                let inside = glyph.origin + point(px(1.), glyph.size.height / 2.);
                field.character_index_for_point(inside, window, cx)
            })
        });
        assert_eq!(found, Some(at));
    }
    // One rectangle for each row, stacked without a gap.
    let rows = cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.selection_bounds_for_range(0..end, Bounds::default(), window, cx)
        })
    });
    assert!(rows.len() >= 3);
    assert!(
        rows.windows(2)
            .all(|pair| pair[1].top() == pair[0].bottom())
    );
}

#[gpui::test]
fn a_long_message_scrolls_to_the_caret(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    type_text(&view, cx, &"line\n".repeat(60));
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let text_box = cx
        .debug_bounds("compose-text")
        .unwrap_or_else(|| panic!("no field"));
    assert!(text_box.size.height <= px(12. * 22.));
    let last = bounds(cx, &field, 300..300);
    assert_eq!(last.intersect(&text_box), last, "the caret is in view");
    cx.simulate_keystrokes("cmd-up");
    cx.update(|window, _| window.refresh());
    cx.run_until_parked();
    let first = bounds(cx, &field, 0..0);
    assert_eq!(first.intersect(&text_box), first);
    assert_eq!(field.read_with(cx, |field, _| field.scrolled()), px(0.));
}

#[gpui::test]
fn issue_1454_paste_and_shift_return_work_with_a_hardware_keyboard(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    open(&view, cx);
    type_text(&view, cx, "one");
    cx.simulate_keystrokes("shift-enter");
    type_text(&view, cx, "two");
    cx.simulate_keystrokes("enter");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("three".into()));
    cx.simulate_keystrokes("cmd-v");
    cx.simulate_keystrokes("alt-enter");
    assert_eq!(
        text(&view, cx),
        "one\ntwo\nthree\n",
        "one line for each press"
    );
    assert_eq!(peer.received(&view, cx), [""; 0]);
    press_return(&view, cx, false);
    cx.simulate_keystrokes("cmd-enter");
    assert_eq!(peer.wait(&view, cx, 1), ["paste:one\ntwo\nthree"]);
}

#[gpui::test]
fn the_edit_keys_of_a_hardware_keyboard_edit(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    type_text(&view, cx, "fix the bug\nnow");
    for (keys, left, caret) in [
        ("alt-backspace", "fix the bug\n", 12..12),
        ("up", "fix the bug\n", 0..0),
        ("alt-right", "fix the bug\n", 3..3),
        ("shift-alt-right", "fix the bug\n", 3..7),
        ("cmd-x", "fix bug\n", 3..3),
        ("down", "fix bug\n", 8..8),
        ("cmd-v", "fix bug\n the", 12..12),
        ("shift-up", "fix bug\n the", 4..12),
        ("backspace", "fix ", 4..4),
        ("cmd-a", "fix ", 0..4),
        ("right", "fix ", 4..4),
        ("cmd-backspace", "", 0..0),
    ] {
        cx.simulate_keystrokes(keys);
        let (now, selected) = field.read_with(cx, |field, _| {
            let editor = field.composer().editor();
            (editor.text().to_owned(), editor.selected())
        });
        assert_eq!((now.as_str(), selected), (left, caret), "after {keys}");
    }
}

/// Command-Z in the message, from the keys that a person presses to what the
/// agent gets.
#[gpui::test]
fn command_z_goes_back_in_the_message_and_never_to_a_sent_one(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let field = open(&view, cx);
    press_return(&view, cx, false);
    for word in ["fix", " ", "it"] {
        for c in word.chars() {
            type_text(&view, cx, &c.to_string());
        }
    }
    for marked in ["ｋ", "かんじ", "漢字"] {
        mark(&view, cx, marked);
    }
    // While the IME composes, its keys are not the field's.
    cx.simulate_keystrokes("cmd-z");
    assert_eq!(text(&view, cx), "fix it漢字");
    type_text(&view, cx, "漢字");
    for (keys, left) in [
        ("cmd-z", "fix it"),
        ("cmd-z", "fix "),
        ("cmd-z", ""),
        ("cmd-z", ""),
        ("shift-cmd-z", "fix "),
        ("shift-cmd-z", "fix it"),
        ("cmd-a", "fix it"),
        ("cmd-x", ""),
        ("cmd-z", "fix it"),
        ("shift-cmd-z", ""),
        ("cmd-z", "fix it"),
    ] {
        cx.simulate_keystrokes(keys);
        assert_eq!(text(&view, cx), left, "after {keys}");
    }
    let selected = field.read_with(cx, |field, _| field.composer().editor().selected());
    assert_eq!(selected, 0..6, "the selection comes back");
    // The text that UIKit asks for is the one that is shown.
    let known = cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.text_for_range(0..100, &mut None, window, cx)
        })
    });
    assert_eq!(known.as_deref(), Some("fix it"));

    cx.simulate_keystrokes("cmd-enter");
    assert_eq!(peer.wait(&view, cx, 1), ["paste:fix it"]);
    settle(&view, cx);
    open(&view, cx);
    cx.simulate_keystrokes("cmd-z");
    cx.simulate_keystrokes("shift-cmd-z");
    assert_eq!(text(&view, cx), "");
    assert_eq!(
        peer.received(&view, cx),
        [""; 0],
        "the terminal got the keys"
    );
}

#[gpui::test]
fn issue_1983_a_selection_that_the_system_sets_is_replaced(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    type_text(&view, cx, "Zürich 早晨 recieved ok");
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.set_selected_text_range(10..18, window, cx)
        })
    });
    type_text(&view, cx, "y");
    assert_eq!(text(&view, cx), "Zürich 早晨 y ok");
    let selected = cx.update(|window, cx| {
        field.update(cx, |field, cx| field.selected_text_range(true, window, cx))
    });
    assert_eq!(selected.map(|selected| selected.range), Some(11..11));
    let word = bounds(cx, &field, 10..11);
    assert!(word.size.width > px(0.));
}

#[gpui::test]
fn a_tap_puts_the_caret_and_a_double_tap_selects_a_word(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    type_text(&view, cx, "fix the bug");
    let word = bounds(cx, &field, 5..6);
    let click = |cx: &mut gpui::VisualTestContext, count| {
        cx.simulate_event(gpui::MouseDownEvent {
            position: word.origin + point(px(1.), px(9.)),
            button: gpui::MouseButton::Left,
            click_count: count,
            ..Default::default()
        });
        field.read_with(cx, |field, _| field.composer().editor().selected())
    };
    assert_eq!(click(cx, 1), 5..5);
    assert_eq!(click(cx, 2), 4..7);
    assert_eq!(click(cx, 3), 0..11);
}

/// With the terminal's own policy, UIKit would refuse Paste in the field.
#[gpui::test]
fn no_terminal_edit_policy_covers_the_message_field(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let policy = |cx: &mut gpui::VisualTestContext| {
        cx.update(|window, cx| {
            view.update(cx, |this, _| {
                this.native_edit_availability(window).map(|edit| edit.paste)
            })
        })
    };
    assert_eq!(policy(cx), Some(true), "the terminal says what it can do");
    open(&view, cx);
    assert_eq!(policy(cx), None, "UIKit asks the message field");
}

/// The caret, the text and the peer after each chord.
fn chords(
    view: &Entity<Smoke>,
    cx: &mut gpui::VisualTestContext,
    field: &Entity<ComposeField>,
    steps: &[(&'static str, &str, usize)],
) {
    for (keys, left, caret) in steps {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(text(view, cx), *left, "after {keys}");
        let selected = field.read_with(cx, |field, _| field.composer().editor().selected());
        assert_eq!(selected, *caret..*caret, "after {keys}");
    }
}

/// The chords of yebisu's other fields, over Herdr 1 and 2. Control-B is
/// Herdr's prefix in the terminal.
#[gpui::test]
fn issue_196_control_chords_edit_the_message_and_reach_no_terminal(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, peer) = connected(cx, core);
        let field = open(&view, cx);
        crate::input::tests::line_edit::check_keys(&field, cx, "4321");
        cx.simulate_keystrokes("cmd-down");
        type_text(&view, cx, "\nfix src/main.rs 🦀\nlast");
        chords(
            &view,
            cx,
            &field,
            &[
                ("ctrl-a", "1\nfix src/main.rs 🦀\nlast", 21),
                ("ctrl-u", "1\nfix src/main.rs 🦀\nlast", 21),
                ("ctrl-b", "1\nfix src/main.rs 🦀\nlast", 20),
                ("ctrl-k", "1\nfix src/main.rs 🦀last", 20),
                ("ctrl-h", "1\nfix src/main.rs last", 18),
                ("ctrl-w", "1\nfix last", 6),
                ("ctrl-e ctrl-f", "1\nfix last", 10),
                ("ctrl-a ctrl-d", "1\nix last", 2),
                ("ctrl-k", "1\n", 2),
            ],
        );
        // A chord with another modifier is no line edit, and Control-B is no
        // prefix here: the letter after it is text.
        cx.simulate_keystrokes("ctrl-shift-h ctrl-alt-w cmd-ctrl-u ctrl-b");
        cx.simulate_input("c");
        assert_eq!(text(&view, cx), "1c\n", "core {core}");
        assert_eq!(peer.received(&view, cx), [""; 0], "core {core}");
    }
}

/// The input method has the chords while it composes; what Control did in the
/// field before stays as it was.
#[gpui::test]
fn issue_196_a_composition_and_the_other_control_keys_are_left_alone(cx: &mut TestAppContext) {
    let (view, cx, peer) = connected(cx, false);
    let field = open(&view, cx);
    type_text(&view, cx, "one two");
    mark(&view, cx, "へんかん");
    for keys in ["ctrl-h", "ctrl-w", "ctrl-u", "ctrl-k", "ctrl-a", "ctrl-b"] {
        cx.simulate_keystrokes(keys);
        let (shown, marked) = field.read_with(cx, |field, _| {
            let shown = field.composer().view();
            (shown.text.to_owned(), shown.marked)
        });
        assert_eq!(shown, "one twoへんかん", "after {keys}");
        assert_eq!(marked, Some(7..11), "after {keys}");
    }
    type_text(&view, cx, "変換");
    let copied = gpui::ClipboardItem::new_string("old".into());
    cx.write_to_clipboard(copied);
    for keys in ["ctrl-c", "ctrl-enter", "ctrl-backspace", "ctrl-left"] {
        chords(&view, cx, &field, &[(keys, "one two変換", 9)]);
    }
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("old"));
    assert!(view.read_with(cx, |this, _| this.compose_open()));
    assert_eq!(peer.received(&view, cx), [""; 0]);
    cx.simulate_keystrokes("cmd-e");
    assert!(!view.read_with(cx, |this, _| this.compose_open()));
}

/// A chord that the field did not take goes on to UIKit, which would delete or
/// move a second time.
#[gpui::test]
fn issue_196_only_the_chords_of_the_field_stop_there(cx: &mut TestAppContext) {
    let (view, cx, _peer) = connected(cx, false);
    let field = open(&view, cx);
    let taken = |cx: &mut gpui::VisualTestContext, key: &'static str| {
        let key = Keystroke::parse(key).unwrap_or_else(|error| panic!("{key}: {error}"));
        let event = KeyDownEvent {
            keystroke: key,
            is_held: false,
            prefer_character_input: false,
        };
        // Any event of its own starts with nothing prevented.
        cx.simulate_mouse_move(point(px(1.), px(1.)), None, Default::default());
        cx.update(|window, cx| {
            field.update(cx, |field, cx| field.key(&event, window, cx));
            window.default_prevented()
        })
    };
    for key in [
        "ctrl-a", "ctrl-e", "ctrl-b", "ctrl-f", "ctrl-h", "ctrl-d", "ctrl-w", "ctrl-u", "ctrl-k",
    ] {
        assert!(taken(cx, key), "{key} in an empty field");
    }
    assert!(!taken(cx, "ctrl-c"));
    mark(&view, cx, "へんかん");
    assert!(!taken(cx, "ctrl-h"), "the input method's");
}
