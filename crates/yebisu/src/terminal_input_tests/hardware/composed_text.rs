//! #69, #4: characters a layout composes with Option, and dead keys, are
//! typed. Option: Native is the default.
use super::*;
use window::{bytes, commit, events, herdr1, herdr2, keystroke, lift, mark, press, text};

#[gpui::test]
fn issue_69_option_composed_ascii_is_typed_once_each(cx: &mut TestAppContext) {
    let (view, cx, receipts) = herdr1(cx, false);
    let typed = ["@", "[", "{", "\\", "|", "~"];
    for character in typed {
        let key = keystroke("shift-alt-2", Some(character));
        assert!(
            !press(&view, cx, key.clone(), false),
            "{character} was taken as a chord"
        );
        lift(cx, key);
    }
    assert_eq!(events(&view, cx, &receipts), typed.map(text));
}

#[gpui::test]
fn issue_4_option_characters_and_dead_keys_arrive_as_text(cx: &mut TestAppContext) {
    for report_all in [false, true] {
        let (view, cx, receipts) = herdr2(cx, report_all);
        for (name, character) in [
            ("alt-l", "@"),
            ("alt-7", "\\"),
            ("alt-8", "{"),
            ("alt-9", "}"),
        ] {
            let key = keystroke(name, Some(character));
            press(&view, cx, key.clone(), false);
            lift(cx, key);
        }
        mark(&view, cx, "\u{b4}");
        commit(&view, cx, "\u{e9}");
        assert_eq!(
            bytes(&view, cx, &receipts),
            "@\\{}\u{e9}".as_bytes(),
            "report_all={report_all}"
        );
    }
}
