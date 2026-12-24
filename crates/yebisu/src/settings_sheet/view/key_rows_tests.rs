//! Settings › Key bar as a person uses it: every change is made with taps on
//! what is drawn, is on the bar at once, and is there after a restart.
use crate::{
    app::Smoke,
    settings::SettingsHost,
    settings_pages::Page,
    shell::key_band::{bar::Layout, bar_tests, tests as band},
};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px};
use sheprd_client::protocol::{ClientKeyCode, ClientMessage, ClientPaneInputEvent};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};
use yebisu_parity::key_rows::{EDIT_ID, Entry, KeyRows, Surface, Zone};

fn directory(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("key-rows-page-{}-{name}", std::process::id()))
}

fn wait_for(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    ready: impl Fn(&Smoke) -> bool,
) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !view.update(cx, |app, cx| {
        app.poll_settings(cx);
        ready(app)
    }) {
        assert!(Instant::now() < deadline, "timed out: {what}");
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

fn saved(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    wait_for(view, cx, "saved", |app| {
        app.settings
            .as_ref()
            .is_some_and(|host| host.save_status() == crate::settings::SaveStatus::Saved)
    });
}

/// A terminal with a docked software keyboard and the settings in `root`.
fn opened<'a>(
    cx: &'a mut TestAppContext,
    root: &Path,
) -> (
    Entity<Smoke>,
    &'a mut VisualTestContext,
    Receiver<ClientMessage>,
) {
    let (view, cx, replies) = bar_tests::docked_terminal(cx);
    let host = SettingsHost::open(root.into()).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| app.settings = Some(host));
    wait_for(&view, cx, "loaded", |app| {
        app.settings.as_ref().is_some_and(|host| {
            host.loaded() && (host.key_rows.can_edit() || host.key_rows.refused().is_some())
        })
    });
    (view, cx, replies)
}

fn edit_keys(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update_in(cx, |app, window, cx| app.press_bar_key(EDIT_ID, window, cx));
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert!(app.settings_modal);
        assert_eq!(app.settings_page, Page::KeyRows);
    });
}

/// Taps `id`, scrolled into view first as a person would.
fn tap(cx: &mut VisualTestContext, id: &'static str) {
    let panel = cx
        .debug_bounds("settings-panel")
        .unwrap_or_else(|| panic!("no sheet"));
    let header = cx
        .debug_bounds("settings-header")
        .unwrap_or_else(|| panic!("no header"));
    for _ in 0..40 {
        let target = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        let above = target.top() < header.bottom();
        if !above && target.bottom() <= panel.bottom() {
            cx.simulate_click(target.center(), Default::default());
            cx.run_until_parked();
            return;
        }
        cx.simulate_event(gpui::ScrollEvent {
            position: point(panel.right() - px(40.), panel.center().y),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(if above { 100. } else { -100. }))),
            ..Default::default()
        });
        cx.run_until_parked();
    }
    panic!("{id} cannot be reached");
}

fn keys(view: &Entity<Smoke>, cx: &mut VisualTestContext, zone: Zone) -> Vec<Entry> {
    view.read_with(cx, |app, _| {
        app.shell.frame.key_rows.entries(Surface::Row, zone)
    })
}

fn notice(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<String> {
    view.read_with(cx, |app, _| app.shell.key_rows.page.notice.clone())
}

fn builtin(name: &str) -> Entry {
    let id = yebisu_parity::key_rows::catalog::id_of(name);
    Entry::Builtin(id.unwrap_or_else(|| panic!("no key {name}")))
}

fn close(cx: &mut VisualTestContext) {
    let close = cx
        .debug_bounds("settings-close")
        .unwrap_or_else(|| panic!("no Done"));
    cx.simulate_click(close.center(), Default::default());
    cx.run_until_parked();
}

/// Feature F08: which keys are on the bar is a person's choice.
#[gpui::test]
fn keys_are_moved_removed_added_and_reset_with_taps(cx: &mut TestAppContext) {
    let root = directory("moves");
    let (view, cx, _replies) = opened(cx, &root);
    let today = KeyRows::default().entries(Surface::Row, Zone::Keys);
    edit_keys(&view, cx);
    tap(cx, "key-rows-key-alt");
    tap(cx, "key-rows-left");
    assert_eq!(
        keys(&view, cx, Zone::Keys)[..2],
        [builtin("alt"), builtin("ctrl")]
    );
    tap(cx, "key-rows-right");
    assert_eq!(keys(&view, cx, Zone::Keys), today);
    tap(cx, "key-rows-key-caret");
    tap(cx, "key-rows-across");
    assert_eq!(keys(&view, cx, Zone::Menu).last(), Some(&builtin("caret")));
    tap(cx, "key-rows-key-less");
    tap(cx, "key-rows-remove");
    // Two places are free now, before ⋯ and Hide.
    tap(cx, "key-rows-add-enter");
    let last = keys(&view, cx, Zone::Keys);
    assert_eq!(last.len(), 14);
    assert_eq!(last[11..], [builtin("enter"), Entry::More, builtin("hide")]);
    // The bar over the keyboard has it on the next frame.
    let model = view.read_with(cx, |app, _| app.keyboard_bar_model().cloned());
    let model = model.unwrap_or_else(|| panic!("no bar"));
    assert_eq!((model.layout, model.row.len()), (Some(Layout::Row), 14));

    // Added beside the selected key; the fifteenth key is the last one.
    tap(cx, "key-rows-add-page-up");
    assert_eq!(keys(&view, cx, Zone::Keys)[12], builtin("page-up"));
    assert_eq!(notice(&view, cx), None);
    tap(cx, "key-rows-add-page-down");
    assert_eq!(
        keys(&view, cx, Zone::Menu).last(),
        Some(&builtin("page-down"))
    );
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("The key row is full, so Page Down is in ⋯.")
    );

    saved(&view, cx);
    let rows = view.read_with(cx, |app, _| app.shell.frame.key_rows.clone());
    let mut again = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    let deadline = Instant::now() + Duration::from_secs(5);
    while !again.key_rows.can_edit() {
        assert!(Instant::now() < deadline);
        again.poll();
        std::thread::sleep(Duration::from_millis(2));
    }
    assert_eq!(*again.key_rows.rows(), rows, "after a restart");

    // Reset asks once more.
    tap(cx, "key-rows-reset");
    assert_ne!(keys(&view, cx, Zone::Keys), today);
    tap(cx, "key-rows-reset");
    assert_eq!(keys(&view, cx, Zone::Keys), today);
    saved(&view, cx);
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// Issue 2077: a person makes ⇧← and presses it.
#[gpui::test]
fn issue_2077_a_chord_made_in_settings_is_one_tap_on_the_bar(cx: &mut TestAppContext) {
    let root = directory("chord");
    let (view, cx, replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-key-greater");
    tap(cx, "key-rows-remove");
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-save");
    assert_eq!(notice(&view, cx).as_deref(), Some("Choose a key."));
    tap(cx, "key-editor-mod-shift");
    tap(cx, "key-editor-pick-left");
    tap(cx, "key-editor-save");
    assert_eq!(keys(&view, cx, Zone::Keys)[12], Entry::Custom(1000));
    // Changed to ctrl+shift+left: the label follows, the place stays.
    tap(cx, "key-rows-edit-1000");
    tap(cx, "key-editor-mod-ctrl");
    tap(cx, "key-editor-save");
    view.read_with(cx, |app, _| {
        let key = app.shell.frame.key_rows.custom(1000);
        assert_eq!(key.map(|key| key.label()), Some("⌃⇧←"));
    });
    assert_eq!(keys(&view, cx, Zone::Keys)[12], Entry::Custom(1000));
    close(cx);
    band::wait_for_terminal(&view, cx);
    view.update_in(cx, |app, window, cx| app.press_bar_key(1000, window, cx));
    cx.run_until_parked();
    assert_eq!(
        band::received(&replies),
        bar_tests::down(ClientKeyCode::Left, 3)
    );
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

#[gpui::test]
fn a_text_with_return_is_made_changed_and_deleted(cx: &mut TestAppContext) {
    let root = directory("text");
    let (view, cx, replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-text");
    type_into(&view, cx, 2, "git status");
    tap(cx, "key-editor-return-1");
    tap(cx, "key-editor-save");
    assert_eq!(
        notice(&view, cx).as_deref(),
        Some("Type a label for the key.")
    );
    type_into(&view, cx, 0, "status");
    tap(cx, "key-editor-save");
    // The row is full, so the new key is in ⋯.
    assert_eq!(
        keys(&view, cx, Zone::Menu).last(),
        Some(&Entry::Custom(1000))
    );

    tap(cx, "key-rows-edit-1000");
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("one\ntwo".into()));
    tap(cx, "key-editor-paste");
    assert!(cx.debug_bounds("key-editor-lines").is_some());
    tap(cx, "key-editor-save");
    close(cx);
    band::wait_for_terminal(&view, cx);
    view.update_in(cx, |app, window, cx| app.press_bar_key(1000, window, cx));
    cx.run_until_parked();
    assert_eq!(
        band::received(&replies),
        ClientPaneInputEvent::Paste("one\ntwo".into())
    );
    assert_eq!(
        band::received(&replies),
        bar_tests::down(ClientKeyCode::Enter, 0)
    );

    edit_keys(&view, cx);
    tap(cx, "key-rows-edit-1000");
    tap(cx, "key-editor-delete");
    assert!(view.read_with(cx, |app, _| app.shell.frame.key_rows.custom(1000).is_some()));
    tap(cx, "key-editor-delete");
    assert!(view.read_with(cx, |app, _| app.shell.frame.key_rows.custom(1000).is_none()));
    assert!(!keys(&view, cx, Zone::Menu).contains(&Entry::Custom(1000)));
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// Taps the editor's field `index` (label, name, text) and types `text`, as
/// the software keyboard commits it.
fn type_into(view: &Entity<Smoke>, cx: &mut VisualTestContext, index: usize, text: &'static str) {
    tap(
        cx,
        [
            "key-editor-label",
            "key-editor-name",
            "key-editor-text-field",
        ][index],
    );
    cx.simulate_input(text);
    cx.run_until_parked();
    let read = view.read_with(cx, |app, cx| {
        let fields = app.shell.key_rows.fields.as_ref();
        fields.map(|fields| fields.all()[index].read(cx).text().to_owned())
    });
    assert_eq!(read.as_deref(), Some(text));
}

/// Escape leaves the editor, then the sheet; nothing typed reaches the
/// terminal, and an open editor does not survive the sheet.
#[gpui::test]
fn escape_closes_the_editor_first_and_nothing_is_saved(cx: &mut TestAppContext) {
    let root = directory("escape");
    let (view, cx, replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-text");
    type_into(&view, cx, 2, "hunter2");
    view.update_in(cx, |app, window, cx| app.settings_escape(window, cx));
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert!(app.settings_modal && app.shell.key_rows.page.editor.is_none());
    });
    cx.simulate_input("x");
    view.update_in(cx, |app, window, cx| app.settings_escape(window, cx));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |app, _| app.settings_modal));
    assert!(!root.join("yebisu-key-rows.json").exists());
    band::wait_for_terminal(&view, cx);
    band::press_row_key(&view, cx, "esc");
    assert_eq!(
        band::received(&replies),
        bar_tests::down(ClientKeyCode::Esc, 0),
        "typed text reached the terminal"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// docs/p10-settings.md: only an explicit Reset replaces a file that this
/// build cannot read.
#[gpui::test]
fn a_refused_file_is_replaced_only_by_its_button(cx: &mut TestAppContext) {
    let root = directory("refused");
    let file = root.join("yebisu-key-rows.json");
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(&file, br#"{"version":2}"#).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx, _replies) = opened(cx, &root);
    edit_keys(&view, cx);
    assert!(cx.debug_bounds("key-rows-new").is_none());
    let read = || std::fs::read(&file).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(read(), br#"{"version":2}"#);
    tap(cx, "key-rows-replace");
    saved(&view, cx);
    assert_ne!(read(), br#"{"version":2}"#);
    assert!(cx.debug_bounds("key-rows-new").is_some());
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}
