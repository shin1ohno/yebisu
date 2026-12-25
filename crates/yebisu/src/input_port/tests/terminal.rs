//! Keys, text and compositions at the terminal.
use super::support::terminal;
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
        this.shell.fit.too_small.is_none()
    });
    desk.press("a");
    assert_eq!(
        desk.received(),
        ["w1:p1:a"],
        "nothing typed then came later"
    );
    assert_eq!(desk.notice(), None, "the next key ends the notice");
}

/// A dead key goes to UIKit, which types it later than anything the app can
/// queue (recordings F2 and F3). The app has UIKit deliver it before the core
/// takes the wait for over.
#[gpui::test]
fn text_uikit_still_holds_is_delivered_before_the_wait_ends(cx: &mut TestAppContext) {
    let mut desk = terminal(cx);
    // UIKit holds the text of the press back; the next key overtakes it.
    desk.uikit_holds("´");
    desk.dead_key("'");
    desk.press("cmd-,");
    desk.press("escape");
    desk.press("a");
    assert_eq!(desk.received(), ["´", "a"].map(|e| format!("w1:p1:{e}")));
    assert!(desk.update(|this, _, _| this.input_port.core.is_idle()));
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
