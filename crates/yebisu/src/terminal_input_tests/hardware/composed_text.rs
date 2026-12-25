//! #69, #4: characters a layout composes with Option, and dead keys, are
//! typed. Option: Native is the default.
use super::*;
use crate::{app::Smoke, settings::SettingsHost};
use std::time::{Duration, Instant};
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
    assert_eq!(committed(events(&view, cx, &receipts)), typed.concat());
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

/// Loads settings as a new install does: from a folder with no file yet.
fn first_settings(view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, name: &str) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("yebisu-first-{name}-{}", std::process::id()));
    view.update(cx, |this, _| {
        this.settings = Some(SettingsHost::open(root).unwrap_or_else(|e| panic!("settings: {e}")));
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < deadline, "settings did not load");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// With the settings of a new install, @ on a Swedish layout is Option-2.
#[gpui::test]
fn review_11048544912_option_2_types_an_at_sign_with_the_first_settings(cx: &mut TestAppContext) {
    let key = keystroke("alt-2", Some("@"));
    let (view, cx, receipts) = herdr1(cx, false);
    first_settings(&view, cx, "herdr1");
    assert!(!press(&view, cx, key.clone(), false), "taken as a chord");
    lift(cx, key.clone());
    assert_eq!(events(&view, cx, &receipts), [text("@")]);
    let (view, cx, receipts) = herdr2(cx, true);
    first_settings(&view, cx, "herdr2");
    assert!(!press(&view, cx, key.clone(), false), "taken as a chord");
    lift(cx, key);
    assert_eq!(bytes(&view, cx, &receipts), b"@");
}
