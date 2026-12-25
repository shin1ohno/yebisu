//! Shell line editing chords in yebisu's own fields (#196): the ranges, then
//! every field through a window's key dispatch.
use crate::input::{Input, LineEdit};
use gpui::{
    Context, Entity, EntityInputHandler, FocusHandle, Keystroke, Render, TestAppContext,
    VisualTestContext,
};

fn edit(text: &str, selected: std::ops::Range<usize>, key: &'static str) -> Option<LineEdit> {
    let mut input = Input::default();
    input.set_text(text.into());
    input.selected = selected;
    let key = Keystroke::parse(key).unwrap_or_else(|e| panic!("{key}: {e}"));
    input.line_edit(&key)
}

#[test]
fn issue_196_each_chord_edits_its_range() {
    use LineEdit::{Caret, Delete};
    // 日本 is two units, the crab two units of one character.
    let text = "ab 日本 🦀x\nsecond";
    for (at, key, expected) in [
        (6, "ctrl-a", Caret(0)),
        (6, "ctrl-e", Caret(9)),
        (8, "ctrl-b", Caret(6)),
        (6, "ctrl-f", Caret(8)),
        (0, "ctrl-b", Caret(0)),
        (16, "ctrl-f", Caret(16)),
        (8, "ctrl-h", Delete(6..8)),
        (6, "ctrl-d", Delete(6..8)),
        (0, "ctrl-h", Delete(0..0)),
        (16, "ctrl-d", Delete(16..16)),
        (5, "ctrl-w", Delete(3..5)),
        (6, "ctrl-w", Delete(3..6)),
        (0, "ctrl-w", Delete(0..0)),
        (5, "ctrl-u", Delete(0..5)),
        (5, "ctrl-k", Delete(5..9)),
        (9, "ctrl-k", Delete(9..10)),
        (12, "ctrl-a", Caret(10)),
        (12, "ctrl-u", Delete(10..12)),
        (12, "ctrl-k", Delete(12..16)),
    ] {
        assert_eq!(edit(text, at..at, key), Some(expected), "{key} at {at}");
    }
    // A selection is what goes, and the caret leaves it on its side.
    for key in ["ctrl-h", "ctrl-d", "ctrl-w", "ctrl-u", "ctrl-k"] {
        assert_eq!(edit(text, 1..4, key), Some(Delete(1..4)), "{key}");
    }
    assert_eq!(edit(text, 1..4, "ctrl-b"), Some(Caret(1)));
    assert_eq!(edit(text, 1..4, "ctrl-f"), Some(Caret(4)));
    for key in ["h", "cmd-h", "ctrl-alt-h", "ctrl-shift-a", "ctrl-c"] {
        assert_eq!(edit(text, 5..5, key), None, "{key}");
    }
    // The input method owns the chords while it composes.
    let mut input = Input::default();
    input.replace(None, "へんかん", true, None);
    let key = Keystroke::parse("ctrl-h").unwrap_or_else(|e| panic!("{e}"));
    assert_eq!(input.line_edit(&key), None);
}

/// Types into the field `make` builds, then edits with keys alone.
pub(crate) fn check_field<V: EntityInputHandler + Render>(
    cx: &mut TestAppContext,
    make: impl FnOnce(&mut Context<V>) -> V,
    focus: impl Fn(&V) -> FocusHandle,
) {
    let (field, cx) = cx.add_window_view(|_, cx| make(cx));
    cx.update(|window, cx| {
        let focus = field.read_with(cx, |field, _| focus(field));
        focus.focus(window, cx);
        window.activate_window();
    });
    cx.run_until_parked();
    // Digits: the port field takes nothing else.
    check_keys(&field, cx, "4321");
}

pub(crate) fn text<V: EntityInputHandler>(field: &Entity<V>, cx: &mut VisualTestContext) -> String {
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field
                .text_for_range(0..99, &mut None, window, cx)
                .unwrap_or_default()
        })
    })
}

pub(crate) fn check_keys<V: EntityInputHandler>(
    field: &Entity<V>,
    cx: &mut VisualTestContext,
    typed: &str,
) {
    let write = |cx: &mut VisualTestContext, typed: &str| {
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                field.replace_text_in_range(Some(0..99), typed, window, cx);
            });
        });
        cx.run_until_parked();
    };
    write(cx, typed);
    assert_eq!(text(field, cx), typed, "typed");
    for (keys, left) in [
        ("ctrl-h", "432"),
        ("ctrl-a ctrl-d", "32"),
        ("ctrl-f ctrl-k", "3"),
        ("ctrl-e ctrl-w", ""),
    ] {
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(text(field, cx), left, "{keys}");
    }
    write(cx, typed);
    cx.simulate_keystrokes("ctrl-b ctrl-u");
    cx.run_until_parked();
    assert_eq!(text(field, cx), "1", "ctrl-u");
}

/// Add host's Host field, which has no element of its own that hears keys.
#[gpui::test]
fn issue_196_the_host_field_edits_with_control_chords(cx: &mut TestAppContext) {
    use crate::{app::Smoke, shell::add_host::SheetMode};
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(gpui::px(1200.), gpui::px(1000.)));
    cx.update(|window, cx| {
        window.activate_window();
        view.update(cx, |this, cx| {
            this.setup.loaded = true;
            this.hosts_open_add(SheetMode::Add, "", cx);
            this.focus.focus(window, cx);
        });
    });
    cx.run_until_parked();
    check_keys(&view, cx, "4321");
}

#[gpui::test]
fn issue_196_find_and_the_port_field_edit_with_control_chords(cx: &mut TestAppContext) {
    check_field(cx, crate::find::field::Field::new, |field| {
        field.focus.clone()
    });
    check_field(cx, crate::shell::forward_sheet::PortField::new, |field| {
        field.focus_handle()
    });
}
