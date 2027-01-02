//! Keys, text and compositions at the terminal.
use super::support::{Desk, press_keys, repeat_counts, terminal};
use crate::input_port::world::field::PALETTE;
use gpui::{EntityInputHandler as _, TestAppContext, px, size};

#[gpui::test]
fn every_way_to_type_reaches_the_terminal_once_and_in_order(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.press("a"); // a hardware key
    desk.insert("b"); // the software keyboard
    desk.mark("か");
    desk.mark("かな");
    desk.insert("仮名"); // the input source commits
    desk.press("enter");
    desk.press("ctrl-c");
    desk.press("up");
    desk.press("'"); // a key a layout may hold back
    assert_eq!(
        desk.received(),
        ["a", "b", "仮名", "Enter", "ctrl-c", "Up", "'"].map(|e| format!("w1:p1:{e}"))
    );
    assert_eq!(desk.notice(), None);
}

#[gpui::test]
fn a_held_key_repeats_and_only_its_own_release_ends_it(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.down("x");
    desk.held("x");
    desk.held("x");
    desk.up("x");
    desk.down("left");
    desk.held("left");
    desk.up("left");
    assert_eq!(
        desk.received(),
        ["x", "x", "x", "Left", "Left~"].map(|e| format!("w1:p1:{e}"))
    );
}

#[gpui::test]
fn typing_needs_no_tap_after_settings(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.mark("にほ");
    desk.uikit_holds("にほ"); // it says the end once more
    desk.press("cmd-,");
    desk.press("q"); // for no place
    desk.press("escape");
    desk.press("a");
    desk.mark("ん");
    desk.insert("ん");
    assert_eq!(
        desk.received(),
        ["にほ", "a", "ん"].map(|e| format!("w1:p1:{e}"))
    );
}

/// Past fault F52 (6bae5a8): the keyboard left too little room, the window
/// said so and gave up text input, the keyboard closed, the terminal fitted
/// again and the keyboard came back, about twice a second.
#[gpui::test]
fn a_window_too_small_keeps_the_keyboard_and_refuses_aloud(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.cx.simulate_resize(size(px(260.), px(150.)));
    desk.frames();
    assert!(desk.update(|this, _, _| this.shell.fit.too_small.is_some()));
    assert!(!desk.update(|this, _, _| this.hardware_keyboard_attached()));
    assert!(desk.accepts(), "the keyboard would close and open again");
    desk.insert("lost");
    let notice = desk.notice();
    assert!(notice.is_some(), "nobody was told");
    desk.press("enter");
    desk.cx.simulate_resize(size(px(1200.), px(1000.)));
    desk.frames();
    desk.until("the terminal again", |this| {
        this.shell.fit.too_small.is_none() && this.typing_is_live()
    });
    desk.press("a");
    assert_eq!(
        desk.received(),
        ["w1:p1:a"],
        "nothing typed then came later"
    );
    assert_eq!(desk.notice(), None, "the next key ends the notice");
}

/// A letter of an input source comes from UIKit later than anything the app
/// can queue (recordings F2 and F3). The app has UIKit deliver it before the
/// core takes the wait for over.
#[gpui::test]
fn text_uikit_still_holds_is_delivered_before_the_wait_ends(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.press_for_uikit();
    // UIKit holds the text of the press back; the next keys overtake it.
    desk.uikit_holds("あ");
    desk.press("cmd-,");
    desk.press("escape");
    desk.press("a");
    assert_eq!(desk.received(), ["あ", "a"].map(|e| format!("w1:p1:{e}")));
    assert!(desk.update(|this, _, _| this.input_port.core.is_idle()));
}

/// A command that waited opens a field in the block: UIKit is shown its
/// document in the same block, and the letter behind it goes there. The
/// palette, as Command-F is a shortcut on Apple systems only.
#[gpui::test]
fn a_letter_behind_a_waiting_command_goes_where_it_leads(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.press_for_uikit();
    desk.uikit_holds("あ");
    let view = desk.view.clone();
    desk.cx.update(|window, cx| {
        for key in ["cmd-shift-p", "k"] {
            let keystroke = gpui::Keystroke::parse(key)
                .unwrap_or_else(|e| panic!("{key}: {e}"))
                .with_simulated_ime();
            window.dispatch_keystroke(keystroke, cx);
        }
        assert_eq!(view.read(cx).top_surface(), None, "it did not wait");
    });
    desk.cx.run_until_parked();
    let typed = desk.update(|this, _, _| this.field_text(PALETTE).map(str::to_owned));
    assert_eq!(typed.as_deref(), Some("k"));
    assert_eq!(desk.received(), ["w1:p1:あ"]);
}

/// After a stall herdr-uikit's repeat timer fires before the release that
/// waits behind it is seen: a letter that was down for 60 ms was typed three
/// times. A repeat counts only if the key is still down a frame later.
#[gpui::test]
fn a_repeat_with_its_release_right_behind_it_types_nothing(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let send = |desk: &mut Desk<'_>, held: bool| {
        desk.cx.update(|window, cx| {
            let keystroke = gpui::Keystroke::parse("a").unwrap_or_else(|e| panic!("{e}"));
            let event = gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: keystroke.clone().with_simulated_ime(),
                is_held: held,
                prefer_character_input: false,
            });
            window.dispatch_event(event, cx);
        });
    };
    send(&mut desk, false);
    send(&mut desk, true);
    desk.up("a");
    repeat_counts(desk.cx);
    assert_eq!(desk.received(), ["w1:p1:a"]);

    // Held for real, each repeat counts once.
    send(&mut desk, false);
    for _ in 0..2 {
        send(&mut desk, true);
        repeat_counts(desk.cx);
    }
    desk.up("a");
    repeat_counts(desk.cx);
    assert_eq!(desk.received(), ["w1:p1:a", "w1:p1:a", "w1:p1:a"]);
}

/// The timer of a held key fires, and text comes from elsewhere before the
/// frame that the repeat waits for: what the person sees behind it is the
/// text, and the letter does not come once more.
#[gpui::test]
fn a_repeat_with_text_right_behind_it_types_nothing(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let held = |desk: &mut Desk<'_>| {
        desk.cx.update(|window, cx| {
            let keystroke = gpui::Keystroke::parse("x").unwrap_or_else(|e| panic!("{e}"));
            let event = gpui::PlatformInput::KeyDown(gpui::KeyDownEvent {
                keystroke: keystroke.with_simulated_ime(),
                is_held: true,
                prefer_character_input: false,
            });
            window.dispatch_event(event, cx);
        });
    };
    desk.down("x");
    held(&mut desk);
    desk.insert("b");
    repeat_counts(desk.cx);
    assert_eq!(desk.received(), ["w1:p1:x", "w1:p1:b"]);
    // The end of a composition is text as well.
    held(&mut desk);
    desk.mark("か");
    desk.insert("蚊");
    repeat_counts(desk.cx);
    assert_eq!(desk.received(), ["w1:p1:蚊"]);
    // The key is still down, and the next repeat counts.
    held(&mut desk);
    repeat_counts(desk.cx);
    assert_eq!(desk.received(), ["w1:p1:x"]);
}

/// UIKit marks no Korean. It inserts a syllable and rewrites it: a selection
/// over it, `deleteBackward`, `insertText` (F23). The program gets each
/// syllable once, and the open one is drawn at the cursor meanwhile, where
/// UIKit is told that it is.
#[gpui::test]
fn a_korean_word_arrives_whole_and_its_open_syllable_is_drawn(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    desk.press("$");
    for syllables in [&["ㅎ", "하", "한"][..], &["ㄱ", "그", "글"]] {
        for (at, syllable) in syllables.iter().enumerate() {
            desk.korean(at > 0, syllable);
            let (drawn, marked) = desk.update(|this, window, cx| {
                (
                    this.composed().to_owned(),
                    this.marked_text_range(window, cx),
                )
            });
            assert!(drawn.ends_with(syllable), "{drawn} for {syllable}");
            assert_eq!(marked, None, "UIKit marked nothing");
        }
    }
    let caret = desk.update(|this, window, cx| {
        let end = this.selected_text_range(false, window, cx)?.range.end;
        let cursor = this
            .terminal
            .geometry
            .cursor(this.terminal.live.surface.as_deref());
        let drawn = this.bounds_for_range(end..end, cursor, window, cx)?;
        Some((drawn.left() - cursor.left(), cursor.size.width))
    });
    let (from_cursor, cell) = caret.unwrap_or_else(|| panic!("no caret"));
    assert!(
        from_cursor > px(0.) && from_cursor <= cell * 4.,
        "the caret stands after the text drawn at the cursor: {from_cursor:?}"
    );
    desk.press("enter");
    assert_eq!(desk.update(|this, _, _| this.composed().to_owned()), "");
    let sent = desk.received();
    let mut line = String::new();
    for event in &sent {
        match event.strip_prefix("w1:p1:").unwrap_or(event) {
            "Backspace" => drop(line.pop()),
            "Enter" => line.push('\n'),
            text => line.push_str(text),
        }
    }
    assert_eq!(line, "$한글\n", "{sent:?}");
}

/// The accent of a dead key is drawn at the cursor and is not in the document
/// UIKit reads (F31 to F34): the next key puts it on its letter, or comes
/// after it, or takes it away.
#[gpui::test]
fn an_accent_waits_at_the_cursor_for_the_next_key(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    let open = |desk: &mut Desk<'_>, shown: &str| {
        desk.update(|this, window, cx| {
            assert_eq!(this.composition_shown().0, shown);
            assert_eq!(this.composing_at_terminal(), !shown.is_empty());
            assert_eq!(this.marked_text_range(window, cx), None);
            let end = this.text_length_utf16(window, cx).unwrap_or_default();
            let text = this.text_for_range(0..end, &mut None, window, cx);
            assert!(!text.unwrap_or_default().contains('´'), "UIKit reads it");
        });
    };
    desk.press("$");
    desk.dead_key("´");
    open(&mut desk, "´");
    assert_eq!(desk.received(), ["w1:p1:$"], "it has not been typed");
    desk.press_with_text("e", "é");
    open(&mut desk, "");
    desk.dead_key("´");
    press_keys(&desk.view, desk.cx, "left");
    desk.dead_key("´");
    press_keys(&desk.view, desk.cx, "backspace");
    open(&mut desk, "");
    desk.press("a");
    assert_eq!(
        desk.received(),
        ["é", "´", "Left", "a"].map(|e| format!("w1:p1:{e}"))
    );
}
