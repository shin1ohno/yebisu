//! What App Store reviews asked of the key bar: a key that is there with one
//! tap, a chord as one key, and a saved command.
use super::{
    bar_tests::{docked_terminal, down, selected},
    tests::{received, wait_for_terminal},
    *,
};
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext};
use serde_json::{Value, json};
use sheprd_client::protocol::{ClientKeyCode, ClientMessage, ClientPaneInputEvent};
use std::sync::mpsc::Receiver;
use yebisu_parity::key_rows::decode;

/// A terminal with the keys of this file on the bar over a docked keyboard.
fn saved_bar(
    cx: &mut TestAppContext,
    file: Value,
) -> (
    Entity<Smoke>,
    &mut VisualTestContext,
    Receiver<ClientMessage>,
) {
    let (view, cx, replies) = docked_terminal(cx);
    let rows = decode(file.to_string().as_bytes()).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, cx| {
        app.shell.frame.key_rows = rows.into();
        cx.notify();
    });
    cx.run_until_parked();
    (view, cx, replies)
}

/// The keys on the bar, and those in its … menu.
fn shown(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> [Vec<String>; 2] {
    view.read_with(cx, |app, _| {
        let Some(model) = app.keyboard_bar_model() else {
            panic!("no keys are shown");
        };
        let bar = model.items().map(|item| match item {
            bar::Item::Key(key) => key.name.to_string(),
            bar::Item::Arrows(_) => "arrows".into(),
            bar::Item::More => "more".into(),
        });
        let menu = model.menu.iter().map(|key| key.name.to_string());
        [bar.collect(), menu.collect()]
    })
}

/// Presses the key that the bar itself shows under this name.
fn tap(view: &Entity<Smoke>, cx: &mut VisualTestContext, name: &str) {
    let id = view.read_with(cx, |app, _| {
        let model = app.keyboard_bar_model()?;
        model.items().find_map(|item| match item {
            bar::Item::Key(key) if key.name == name => Some(key.id),
            _ => None,
        })
    });
    let id = id.unwrap_or_else(|| panic!("no key {name} on the bar"));
    view.update_in(cx, |app, window, cx| app.press_bar_key(id, window, cx));
    cx.run_until_parked();
}

#[gpui::test]
fn review_10023153413_paste_on_the_bar_is_one_tap(cx: &mut TestAppContext) {
    let keys = ["ctrl", "esc", "tab", "paste", "more"];
    let file = json!({"version": 1, "row": {"keys": keys, "menu": ["slash"]}});
    let (view, cx, replies) = saved_bar(cx, file);
    assert_eq!(shown(&view, cx), [&keys[..], &["slash"]]);
    cx.write_to_clipboard(ClipboardItem::new_string("one tap".into()));
    tap(&view, cx, "paste");
    wait_for_terminal(&view, cx);
    assert_eq!(
        received(&replies),
        ClientPaneInputEvent::Paste("one tap".into())
    );
    // Only once: the next thing that arrives is the next key.
    tap(&view, cx, "esc");
    assert_eq!(received(&replies), down(ClientKeyCode::Esc, 0));
}

#[gpui::test]
fn review_1244358099_a_chord_is_one_tap_and_leaves_no_latch(cx: &mut TestAppContext) {
    let file = json!({
        "version": 1,
        "next_id": 1001,
        "custom": [{"id": 1000, "label": "⌃C", "name": "ctrl-c", "chord": "ctrl+c"}],
        "row": {"keys": ["esc", "tab", "custom:1000", "arrows"], "menu": []}
    });
    let (view, cx, replies) = saved_bar(cx, file);
    let keys = ["esc", "tab", "custom-1000", "arrows"];
    assert_eq!(shown(&view, cx), [&keys[..], &[]]);
    tap(&view, cx, "custom-1000");
    assert_eq!(received(&replies), down(ClientKeyCode::Char('c'), 2));
    assert!(selected(&view, cx).is_empty());
    // No Control is left for the letter after it.
    cx.simulate_input("c");
    assert_eq!(
        received(&replies),
        ClientPaneInputEvent::TextCommit("c".into())
    );
}

/// One line is typed, and several lines are one paste
/// (`a_snippet_is_typed_and_then_return_is_a_key`).
#[gpui::test]
fn review_12477768869_a_saved_command_is_one_tap(cx: &mut TestAppContext) {
    let command = "docker compose logs -f";
    let saved = |id: u32, enter: bool| json!({"id": id, "label": "logs", "name": "logs", "text": command, "enter": enter});
    let file = json!({
        "version": 1,
        "next_id": 1002,
        "custom": [saved(1000, true), saved(1001, false)],
        "row": {"keys": ["custom:1000", "custom:1001", "esc"], "menu": []}
    });
    let (view, cx, replies) = saved_bar(cx, file);
    let typed = ClientPaneInputEvent::TextCommit(command.into());
    tap(&view, cx, "custom-1000");
    assert_eq!(received(&replies), typed);
    assert_eq!(received(&replies), down(ClientKeyCode::Enter, 0));
    tap(&view, cx, "custom-1001");
    assert_eq!(received(&replies), typed);
    tap(&view, cx, "esc");
    assert_eq!(received(&replies), down(ClientKeyCode::Esc, 0), "no Return");
}
