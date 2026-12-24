use super::*;
use crate::device_check::bench_tests::{Bench, catalog, poll_ahead, received};
use gpui::{ClipboardEntry, TestAppContext};
use serde_json::json;
use std::time::Duration;

#[test]
fn every_option_of_the_settings_file_can_be_set_and_nothing_else() {
    // The names and values are the file's own: what is set here and saved
    // reads back the same.
    let mut values = Values::default();
    let options = [
        ("board_hidden", json!(true)),
        ("command_key", json!("ctrl")),
        ("compact", json!(true)),
        ("copy_on_select", json!(true)),
        ("drag_select", json!(false)),
        ("japanese_candidates", json!("caret")),
        ("option_key", json!("alt")),
        ("return_policy", json!("tap")),
        ("server_keybindings", json!("off")),
        ("shortcut_style", json!("herdr-prefix")),
        ("sidebar_density", json!("roomy")),
        ("terminal_font_family", json!("Menlo")),
        ("terminal_font_size", json!(18.0)),
        ("terminal_priority", json!(true)),
        ("text_scale_percent", json!(125)),
        ("theme", json!("high-contrast")),
    ];
    for (option, value) in &options {
        let before = values.clone();
        set(&mut values, option, value).unwrap_or_else(|error| panic!("{option}: {error}"));
        assert_ne!(values, before, "{option} changed nothing");
        assert_eq!(get(&values, option).as_ref(), Some(value), "{option}");
        // And back again, as the next gesture needs it.
        let mut back = values.clone();
        let old = get(&before, option).unwrap_or_else(|| panic!("{option}"));
        set(&mut back, option, &old).unwrap_or_else(|error| panic!("{option}: {error}"));
        assert_eq!(back, before, "{option}");
    }
    let root = crate::device_check::bench_tests::scratch("acts-options");
    crate::settings::save_copy(&root, &values).unwrap_or_else(|error| panic!("{error}"));
    let file = crate::device_check::bench_tests::json(&root.join("yebisu-settings.json"));
    for (option, value) in &options {
        assert_eq!(file[*option], *value, "{option}");
    }
    let _ = std::fs::remove_dir_all(root);
    // Every two-way choice is covered, also one added later.
    for field in FIELDS {
        assert!(options.iter().any(|(option, _)| *option == field.key));
    }
    for (option, value) in [
        ("option_key", json!("Alt")),
        ("option_key", json!(true)),
        ("compact", json!("yes")),
        ("theme", json!("solarized")),
        ("text_scale_percent", json!(133)),
        ("terminal_font_size", json!(500)),
        ("no_such_option", json!(1)),
    ] {
        assert!(
            set(&mut values.clone(), option, &value).is_err(),
            "{option}"
        );
    }
}

#[test]
fn a_host_name_says_its_herdr() {
    assert!(matches!(kind("h1b"), Ok(HerdrKind::Herdr1)));
    assert!(matches!(kind("h2"), Ok(HerdrKind::Herdr2)));
    assert!(kind("owner@own-host").is_err());
}

#[gpui::test]
fn an_act_no_host_took_is_an_error(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    view.update(cx, |this, cx| {
        let act = Act::Popup {
            host: "h1".into(),
            show: true,
        };
        let error = perform(this, &act, SystemTime::now(), cx).err();
        assert!(error.is_some_and(|error| error.to_string().contains("popup")));
    });
}

#[gpui::test]
fn the_pasteboard_gets_the_text_or_a_picture_of_that_size(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let act = |view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, act: Act| {
        view.update(cx, |this, cx| perform(this, &act, SystemTime::now(), cx))
            .unwrap_or_else(|error| panic!("{error}"));
        cx.run_until_parked();
    };
    let text = "貼り付ける文".to_owned();
    act(&view, cx, Act::CopyText { text: text.clone() });
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(text));
    act(
        &view,
        cx,
        Act::CopyImage {
            width: 60,
            height: 40,
        },
    );
    let item = cx.update(|_, cx| cx.read_from_clipboard());
    let Some(ClipboardEntry::Image(picture)) =
        item.and_then(|item| item.entries.into_iter().next())
    else {
        panic!("no picture");
    };
    let pixels = image::load_from_memory(&picture.bytes)
        .unwrap_or_else(|error| panic!("{error}"))
        .to_rgb8();
    assert_eq!(pixels.dimensions(), (60, 40));
    // Its corners and halves differ, so a turned or cut one shows.
    assert_ne!(pixels.get_pixel(1, 1), pixels.get_pixel(58, 1));
    assert_ne!(pixels.get_pixel(30, 1), pixels.get_pixel(30, 38));
    view.update(cx, |this, cx| {
        for (width, height) in [(0, 1), (1, 0), (MAX_SIDE + 1, 1)] {
            let act = Act::CopyImage { width, height };
            assert!(perform(this, &act, SystemTime::now(), cx).is_err());
        }
    });
}

#[gpui::test]
fn a_practice_host_stays_in_memory_and_the_owners_hosts_are_not_dialed(cx: &mut TestAppContext) {
    let bench = Bench::new("acts-list");
    let (view, cx) = bench.launch(catalog(), cx);
    let own = "owner@own-host".to_owned();
    view.update(cx, |this, cx| {
        let act = Act::Open { host: "h1".into() };
        perform(this, &act, SystemTime::now(), cx).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(this.setup.hosts, [own.clone(), practice::address("h1")]);
        assert_eq!(this.terminal.reconnect.target, practice::address("h1"));
        assert!(!this.board.hidden.contains_key(&own), "not dialed");
        assert!(!shown(this, "h1"), "it has not answered yet");
        leave(this, None, cx);
        assert_eq!(this.setup.hosts, [own]);
        assert!(!this.terminal.open, "the host list");
    });
    received("nothing records here");
    poll_ahead(&view, cx, Duration::ZERO);
}
