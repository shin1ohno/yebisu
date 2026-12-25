//! What each key becomes on the wire.
use super::support::{Desk, describe, terminal};
use gpui::{ClipboardItem, TestAppContext};
use yebisu_input::{Mods, Phase, Stroke};

fn w1(events: &[&str]) -> Vec<String> {
    events.iter().map(|e| format!("w1:p1:{e}")).collect()
}

fn reports(desk: &mut Desk<'_>, all: bool) {
    desk.view.update(desk.cx, |this, _| {
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        live.keyboard_report_all = all;
        live.dirty = true;
    });
    desk.until("the keyboard mode", |this| {
        this.terminal.live.keyboard_report_all == all
    });
}

/// herdr-uikit lists a key command for each Return chord, so UIKit hands the
/// app the same press on a Mac as on an iPad.
#[gpui::test]
fn return_and_control_letters_keep_exactly_their_modifiers(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let chords = [
        ("enter", "Enter"),
        ("ctrl-enter", "ctrl-Enter"),
        ("shift-enter", "shift-Enter"),
        ("alt-enter", "alt-Enter"),
        ("alt-shift-enter", "alt-shift-Enter"),
        ("ctrl-a", "ctrl-a"),
        ("ctrl-c", "ctrl-c"),
        ("ctrl-j", "ctrl-j"),
        ("ctrl-s", "ctrl-s"),
        ("ctrl-x", "ctrl-x"),
    ];
    for report in [false, true] {
        reports(&mut desk, report);
        let mut expected = Vec::new();
        for (press, sent) in chords {
            desk.down(press);
            desk.held(press);
            desk.up(press);
            desk.up(press); // a second release is nobody's
            expected.extend([format!("w1:p1:{sent}"), format!("w1:p1:{sent}~")]);
            if report {
                expected.push(format!("w1:p1:{sent}^"));
            }
        }
        assert_eq!(desk.received(), expected, "report={report}");
    }
    // The Linux catalog of a host test has this chord for Zoom.
    let chord = Stroke::new("enter", Mods::CONTROL.with(Mods::SHIFT));
    let sent = super::super::wire::key(&chord, Phase::Press, true);
    assert_eq!(
        sent.as_ref().map(describe).as_deref(),
        Some("ctrl-shift-Enter")
    );
}

#[gpui::test]
fn a_program_that_asked_for_releases_gets_each_promised_one(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    reports(&mut desk, true);
    desk.down("left");
    desk.press("cmd-,"); // the place changes under the key
    desk.up("left");
    desk.press("escape");
    desk.press("right");
    assert_eq!(
        desk.received(),
        w1(&["Left", "Left^", "Right", "Right^"]),
        "the release of a key belongs to the terminal it was pressed in"
    );
}

#[gpui::test]
fn a_composition_takes_return_and_escape_but_not_control_c(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    for chord in [
        "enter",
        "ctrl-enter",
        "shift-enter",
        "alt-enter",
        "escape",
        "left",
    ] {
        desk.mark("a😀かな");
        desk.press(chord);
        assert_eq!(
            desk.update(|this, _, _| this.composed().to_owned()),
            "a😀かな",
            "{chord} is the input source's"
        );
        desk.mark(""); // which cancels it here
    }
    for chord in ["ctrl-c", "ctrl-d"] {
        desk.mark("けす");
        desk.press(chord);
        assert_eq!(desk.update(|this, _, _| this.composed().to_owned()), "");
        desk.press("z");
    }
    assert_eq!(desk.received(), w1(&["ctrl-c", "z", "ctrl-d", "z"]));
}

#[gpui::test]
fn option_and_command_mean_what_settings_say(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.cx
        .write_to_clipboard(ClipboardItem::new_string("clip".into()));
    desk.press("π"); // Option-P, as the layout types it
    desk.press("cmd-v");
    desk.update(|this, _, _| {
        this.terminal.input.options.option_alt = true;
        this.terminal.input.options.command_control = true;
    });
    desk.press("alt-p");
    desk.press("cmd-e");
    assert_eq!(desk.received(), w1(&["π", "[clip]", "alt-p", "ctrl-e"]));
}

/// A software keyboard's or a dictation's Control letter is one character of
/// text; Return and Tab come the same way.
#[gpui::test]
fn control_characters_in_text_are_keys(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    for text in ["\u{3}", "\n", "\t", "ls\n"] {
        desk.insert(text);
    }
    let sent = desk.received();
    assert_eq!(sent.first().map(String::as_str), Some("w1:p1:ctrl-c"));
    assert_eq!(sent.len(), 4, "{sent:?}");
}

/// Backspace and Escape come from UIKit as edits of the marked text.
#[gpui::test]
fn uikit_edits_and_cancels_the_marked_text(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, window, cx| {
        use gpui::EntityInputHandler as _;
        this.replace_and_mark_text_in_range(None, "かな😀変換", Some(2..4), window, cx);
        let selected = this
            .selected_text_range(false, window, cx)
            .unwrap_or_else(|| panic!("selection"));
        assert_eq!(selected.range, 2..4);
        this.replace_text_in_range(Some(selected.range), "", window, cx);
        assert_eq!(this.composed(), "かな変換");
        assert_eq!(this.marked_text_range(window, cx), Some(0..4));
        this.replace_text_in_range(Some(1..2), "名", window, cx);
        assert_eq!(this.composed(), "か名変換");
        this.replace_text_in_range(Some(0..4), "", window, cx);
        assert_eq!(this.marked_text_range(window, cx), None);
        this.replace_and_mark_text_in_range(None, "a😀b", Some(2..2), window, cx);
        assert_eq!(
            this.selected_text_range(false, window, cx).map(|s| s.range),
            Some(1..1),
            "never inside a character"
        );
    });
    desk.unmark();
    assert_eq!(desk.received(), w1(&["a😀b"]));
}

/// The key band's Control and Alt are for the next character, whoever types
/// it, and for that one only.
#[gpui::test]
fn a_latch_is_for_one_character_at_this_terminal(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    // The band goes with the software keyboard, and takes its latch along.
    crate::shell::key_band::tests::float_keyboard(&desk.view, desk.cx);
    desk.fit();
    reports(&mut desk, true);
    let latch = |desk: &mut Desk<'_>, mods: Mods| {
        desk.update(|this, window, cx| this.latch_modifier(mods, window, cx));
    };
    latch(&mut desk, Mods::CONTROL);
    latch(&mut desk, Mods::ALT);
    desk.insert("a");
    desk.insert("b");
    latch(&mut desk, Mods::ALT);
    latch(&mut desk, Mods::ALT); // twice: off
    desk.insert("c");
    latch(&mut desk, Mods::CONTROL);
    desk.press("d");
    desk.press("e");
    assert_eq!(
        desk.received(),
        w1(&[
            "ctrl-alt-a",
            "ctrl-alt-a^",
            "b",
            "c",
            "ctrl-d",
            "ctrl-d^",
            "e"
        ])
    );
    // Another terminal, another key band.
    latch(&mut desk, Mods::CONTROL);
    desk.both(|live| {
        if let Some(snapshot) = live.snapshot.as_mut() {
            std::sync::Arc::make_mut(snapshot).focused_pane_id = Some("w1:p3".into());
        }
    });
    desk.insert("f");
    assert_eq!(desk.received(), ["w1:p3:f"]);
}

/// A held prefix arms once, and its repeat does not end the chord.
#[gpui::test]
fn a_held_prefix_waits_for_one_chord(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.update(|this, _, _| {
        this.actions.herdr_prefix = true;
        let terminal = &this.terminal;
        let config = "[keys]\nprefix = 'ctrl+a'";
        this.actions.host_keys.set_test_config(terminal, config);
    });
    desk.held("ctrl-a"); // of an earlier press
    desk.press("x");
    desk.down("ctrl-a");
    desk.held("ctrl-a");
    assert!(desk.update(|this, _, _| this.actions.host_keys.armed()));
    desk.up("ctrl-a");
    desk.press("ctrl-a"); // the pair is one Control-A
    assert_eq!(desk.received(), w1(&["x", "ctrl-a"]));
}
