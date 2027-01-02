use super::*;
use crate::device_check::bench_tests::{Bench, catalog, turn};
use gpui::{ClipboardEntry, TestAppContext};
use serde_json::json;

/// Where a notification goes is part of a policy in the file, with a name of its
/// own here; `all` is every option as an app without a file has it.
#[test]
fn notifications_and_all_options_at_once_can_be_set() {
    let mut values = Values::default();
    for delivery in ["system", "toast", "off"] {
        set(&mut values, "notification_delivery", &json!(delivery))
            .unwrap_or_else(|error| panic!("{error}"));
        let now = get(&values, "notification_delivery");
        assert_eq!(now, Some(json!(delivery)));
    }
    let changed = crate::device_check::auto::changed();
    let mut values = changed.clone();
    set(&mut values, ALL, &json!("default")).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(values, Values::default());
    for (option, value) in [("notification_delivery", "loud"), (ALL, "other")] {
        assert!(set(&mut values, option, &json!(value)).is_err(), "{option}");
    }
}

/// The owner's own come back whole after a gesture that began without a file.
#[gpui::test]
fn all_options_go_back_at_once(cx: &mut TestAppContext) {
    let bench = Bench::new("acts-all");
    let (view, cx) = bench.launch(catalog(), cx);
    let mut owner = crate::device_check::auto::changed();
    owner.notifications.route = Route::System;
    view.update(cx, |app, cx| {
        restore(app, &Values::default(), cx);
        let all = BTreeSet::from([ALL.to_owned()]);
        revert(app, &all, &owner, cx).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(app.settings_values(), owner);
        assert_eq!(app.notifications.policy.route, Route::System);
        restore(app, &Values::default(), cx);
        let one = BTreeSet::from(["notification_delivery".to_owned()]);
        revert(app, &one, &owner, cx).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(app.notifications.policy.route, Route::System);
        assert!(!app.settings_values().compact, "only that one");
    });
}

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
    let (turn, _alive) = turn();
    view.update(cx, |this, cx| {
        let act = Act::Popup {
            host: "h1".into(),
            show: true,
        };
        let error = perform(this, &act, &turn, cx).err();
        assert!(error.is_some_and(|error| error.to_string().contains("popup")));
    });
}

/// Acts that no host or app can do, and what the refusal names.
pub(in crate::device_check) const REFUSED: &[(&str, &str)] = &[
    (
        r#"{"do": "arrange", "host": "h1", "tabs": 10}"#,
        "1 to 9 tabs",
    ),
    (
        r#"{"do": "fault", "host": "h1", "kind": {"slow_dial": 60001}}"#,
        "a minute at most",
    ),
    (
        r#"{"do": "fault", "host": "h2", "kind": "ack_only"}"#,
        "snapshot",
    ),
    (r#"{"do": "run", "command": "open_px0"}"#, "open_px0"),
    (
        r#"{"do": "agent", "host": "h1", "pane": "p1", "state": "asleep"}"#,
        "asleep",
    ),
    (
        r#"{"do": "open", "host": "h1", "prefix": "a"}"#,
        "no Herdr prefix",
    ),
    (
        r#"{"do": "copy_image", "width": 6, "height": 9000, "noise": true}"#,
        "6 x 9000",
    ),
    (
        r#"{"do": "focus_pane", "host": "h2", "pane": "p2"}"#,
        "pane focus",
    ),
    (r#"{"do": "popup", "host": "h2", "show": true}"#, "popup"),
];

/// None of them is skipped in silence, in the order the runner asks: first the
/// hosts, then the app.
#[gpui::test]
fn an_act_that_cannot_be_done_is_refused(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let hosts = practice::Practice::start();
    let (turn, _alive) = turn();
    for (text, says) in REFUSED {
        let act: Act = serde_json::from_str(text).unwrap_or_else(|error| panic!("{text}: {error}"));
        let refused = match hosts.act(&act) {
            Ok(true) => panic!("{text}: a host did it"),
            Ok(false) => view.update(cx, |this, cx| perform(this, &act, &turn, cx).err()),
            Err(error) => Some(error),
        };
        let refused = refused.unwrap_or_else(|| panic!("{text}: nobody refused it"));
        assert!(
            matches!(refused, Error::DeviceCheck(_) | Error::Practice(_)),
            "{text}: {refused:?}"
        );
        assert!(refused.to_string().contains(says), "{text}: {refused}");
    }
}

#[gpui::test]
fn the_pasteboard_gets_the_text_or_a_picture_of_that_size(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    let (turn, alive) = turn();
    let act = |view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, act: Act| {
        let copying = view
            .update(cx, |this, cx| perform(this, &act, &turn, cx))
            .unwrap_or_else(|error| panic!("{error}"));
        cx.run_until_parked();
        copying.map(|done| done.try_recv().is_ok_and(|copied| copied.is_ok()))
    };
    let text = "貼り付ける文".to_owned();
    let copied = act(&view, cx, Act::CopyText { text: text.clone() });
    assert_eq!(copied, None, "at once");
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(text.clone()));
    let copy_picture = Act::CopyImage {
        width: 60,
        height: 40,
        noise: false,
        text: None,
    };
    let copied = act(&view, cx, copy_picture.clone());
    assert_eq!(copied, Some(true), "it says when it is there");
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
    // Noise stays as large as its pixels, and a text beside a picture is in the
    // same copy.
    let noise = Act::CopyImage {
        width: 200,
        height: 100,
        noise: true,
        text: Some("別の形".into()),
    };
    assert_eq!(act(&view, cx, noise), Some(true));
    let item = cx.update(|_, cx| cx.read_from_clipboard());
    let item = item.unwrap_or_else(|| panic!("nothing was copied"));
    assert_eq!(item.text().as_deref(), Some("別の形"));
    let size = item.entries.iter().find_map(|entry| match entry {
        ClipboardEntry::Image(image) => Some(image.bytes.len()),
        _ => None,
    });
    assert!(size.is_some_and(|size| size > 200 * 100 * 3), "{size:?}");
    view.update(cx, |this, cx| {
        for (width, height) in [(0, 1), (1, 0), (MAX_SIDE + 1, 1)] {
            let act = Act::CopyImage {
                width,
                height,
                noise: false,
                text: None,
            };
            assert!(perform(this, &act, &turn, cx).is_err());
        }
    });
    // The session moved on while the picture was made.
    act(&view, cx, Act::CopyText { text: text.clone() });
    let late = view.update(cx, |this, cx| perform(this, &copy_picture, &turn, cx));
    drop(alive);
    cx.run_until_parked();
    let copied = cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()));
    assert_eq!(copied, Some(text), "the pasteboard is the next gesture's");
    assert!(matches!(late, Ok(Some(done)) if done.try_recv().is_err()));
}

#[gpui::test]
fn a_practice_host_stays_in_memory_and_the_owners_hosts_are_not_dialed(cx: &mut TestAppContext) {
    let bench = Bench::new("acts-list");
    let (view, cx) = bench.launch(catalog(), cx);
    let own = "owner@own-host".to_owned();
    let (turn, _alive) = turn();
    view.update(cx, |this, cx| {
        let act = Act::Open {
            host: "h1".into(),
            prefix: None,
            away: false,
        };
        perform(this, &act, &turn, cx).unwrap_or_else(|error| panic!("{error}"));
        assert_eq!(this.setup.hosts, [own.clone(), practice::address("h1")]);
        assert_eq!(this.terminal.reconnect.target, practice::address("h1"));
        assert!(!this.board.hidden.contains_key(&own), "not dialed");
        assert!(!shown(this, "h1"), "it has not answered yet");
        leave(this, None, cx);
        assert_eq!(this.setup.hosts, [own]);
        assert!(!this.terminal.open, "the host list");
    });
}

#[gpui::test]
fn a_host_that_spoke_another_version_is_opened_anew(cx: &mut TestAppContext) {
    let bench = Bench::new("acts-mismatch");
    let (view, cx) = bench.launch(catalog(), cx);
    let (turn, _alive) = turn();
    let open = |this: &mut Smoke, cx: &mut Context<Smoke>| {
        let act = Act::Open {
            host: "h1".into(),
            prefix: None,
            away: false,
        };
        perform(this, &act, &turn, cx).unwrap_or_else(|error| panic!("{error}"));
    };
    view.update(cx, |this, cx| {
        open(this, cx);
        for hidden in [false, true] {
            let mismatch = sheprd_client::VersionMismatch::DaemonOutdated {
                server_version: Some("0.0.1".into()),
            };
            let _ = this.terminal.link.stop_reason.set(mismatch);
            this.terminal.restore_stop_reason();
            assert!(shown(this, "h1"), "it has said why not");
            if hidden {
                this.select_host_kind("owner@own-host", HerdrKind::Herdr1);
            }
            open(this, cx);
            assert_eq!(this.terminal.reconnect.target, practice::address("h1"));
            assert!(this.terminal.live.version_mismatch.get().is_none());
            assert!(this.terminal.link.stop_reason.get().is_none());
            assert!(!shown(this, "h1"), "it is dialed again");
        }
    });
}

#[gpui::test]
fn an_incompatible_herdr_2_is_an_answer_too(cx: &mut TestAppContext) {
    let bench = Bench::new("acts-core");
    let (view, cx) = bench.launch(catalog(), cx);
    let address = practice::address("h2");
    let dial =
        |view: &gpui::Entity<Smoke>, cx: &mut gpui::VisualTestContext, answer: fn() -> Error| {
            view.update(cx, |this, _| {
                this.select_host_kind(&address, HerdrKind::Herdr2);
                let generation = this.terminal.link.reset_for_core();
                let inbox = this.terminal.link.inbox.clone();
                let column = crate::shell::single_pane::Mailbox::detached();
                let session = crate::core::Session::start(
                    address.clone(),
                    generation,
                    inbox,
                    move || Err(answer()),
                    None,
                    column,
                );
                this.terminal.core = Some(session.unwrap_or_else(|error| panic!("{error}")));
            });
            crate::device_check::bench_tests::wait(view, cx, "the dial", |this| {
                this.terminal
                    .core
                    .as_ref()
                    .is_some_and(|core| core.finished())
            });
            view.update(cx, |this, _| shown(this, "h2"))
        };
    let incompatible = || {
        Error::Core(sheprd_core_client::Error::Compat(
            sheprd_core_client::hello::Mismatch::Newer(u32::MAX),
        ))
    };
    assert!(dial(&view, cx, incompatible));
    assert!(!dial(&view, cx, || Error::Core(
        sheprd_core_client::Error::Lost
    )));
}
