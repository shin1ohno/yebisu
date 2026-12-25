//! Settings › Key bar as a person uses it: every change is made with taps on
//! what is drawn, is on the bar at once, and is there after a restart.
use crate::{
    app::Smoke,
    settings::SettingsHost,
    settings_pages::Page,
    shell::{
        compose_sheet::SECOND_TAP,
        key_band::{bar::Layout, bar_tests, tests as band},
    },
};
use gpui::{Bounds, Entity, Pixels, TestAppContext, VisualTestContext, point, px};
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

/// Taps `id`, scrolled into view first as a person would, and later than the
/// second tap of a double tap comes.
fn tap(cx: &mut VisualTestContext, id: &'static str) {
    cx.executor().advance_clock(SECOND_TAP);
    let mut at = |id| cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    let (panel, header) = (at("settings-panel"), at("settings-header"));
    let list = Bounds::from_corners(header.bottom_left(), panel.bottom_right());
    tap_in(cx, id, list);
}

/// `tap` where the page fills only `list`, as below the sections of a
/// narrow sheet.
fn tap_in(cx: &mut VisualTestContext, id: &'static str, list: Bounds<Pixels>) {
    for _ in 0..40 {
        let target = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        let above = target.top() < list.top();
        if !above && target.bottom() <= list.bottom() {
            cx.simulate_click(target.center(), Default::default());
            cx.run_until_parked();
            return;
        }
        cx.simulate_event(gpui::ScrollEvent {
            position: point(list.right() - px(40.), list.center().y),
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

/// Escape asks about what was typed, leaves the editor, then the sheet;
/// nothing typed reaches the terminal, and an open editor does not survive
/// the sheet.
#[gpui::test]
fn escape_closes_the_editor_first_and_nothing_is_saved(cx: &mut TestAppContext) {
    let root = directory("escape");
    let (view, cx, replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-text");
    type_into(&view, cx, 2, "hunter2");
    // A hardware keyboard's Escape, which the field with the focus sees first.
    cx.simulate_keystrokes("escape");
    read_the_question(cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.read_with(cx, |app, _| {
        assert!(app.settings_modal && app.shell.key_rows.page.editor.is_none());
    });
    cx.simulate_input("x");
    cx.simulate_keystrokes("escape");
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

/// The question about an unsaved key is on the sheet, and long enough there
/// that the next tap or key is an answer.
fn read_the_question(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    assert!(cx.debug_bounds("key-editor-unsaved").is_some(), "not asked");
    assert!(cx.debug_bounds("key-editor-save").is_some(), "it closed");
    cx.executor().advance_clock(Duration::from_secs(1));
    cx.run_until_parked();
}

/// Every way out of the key editor but Save and Delete.
#[derive(Clone, Copy, Debug)]
enum Out {
    Escape,
    Cancel,
    Beside,
    Done,
    OtherPage,
}

impl Out {
    const ALL: [Self; 5] = [
        Self::Escape,
        Self::Cancel,
        Self::Beside,
        Self::Done,
        Self::OtherPage,
    ];

    fn go(self, cx: &mut VisualTestContext) {
        match self {
            Self::Escape => cx.simulate_keystrokes("escape"),
            Self::Cancel => tap(cx, "key-editor-cancel"),
            Self::Beside => {
                let panel = cx.debug_bounds("settings-panel");
                let panel = panel.unwrap_or_else(|| panic!("no sheet"));
                let beside = point(panel.left() / 2., panel.center().y);
                cx.simulate_click(beside, Default::default());
            }
            Self::Done => close(cx),
            Self::OtherPage => tap(cx, "settings-page-input"),
        }
        cx.run_until_parked();
    }

    /// Whether the person is where this way leads.
    fn arrived(self, app: &Smoke) -> bool {
        let editor = app.shell.key_rows.page.editor.is_some();
        let (sheet, page) = match self {
            Self::Escape | Self::Cancel => (true, Page::KeyRows),
            Self::Beside | Self::Done => (false, Page::KeyRows),
            Self::OtherPage => (true, Page::Input),
        };
        !editor && app.settings_modal == sheet && app.settings_page == page
    }
}

fn arrived(view: &Entity<Smoke>, cx: &mut VisualTestContext, out: Out) -> bool {
    view.read_with(cx, |app, _| out.arrived(app))
}

/// A person who typed a snippet and touched something else by mistake is
/// asked once; the same again, or Discard, goes where they wanted to go.
#[gpui::test]
fn an_unsaved_key_is_asked_about_once_on_every_way_out(cx: &mut TestAppContext) {
    let root = directory("unsaved");
    let (view, cx, _replies) = opened(cx, &root);
    for out in Out::ALL {
        for discard in [false, true] {
            edit_keys(&view, cx);
            tap(cx, "key-rows-new");
            tap(cx, "key-editor-text");
            type_into(&view, cx, 2, "git status");
            out.go(cx);
            read_the_question(cx);
            if discard {
                tap_band(cx, "key-editor-discard");
            } else {
                out.go(cx);
            }
            assert!(arrived(&view, cx, out), "{out:?} {discard}");
            assert!(cx.debug_bounds("key-editor-unsaved").is_none());
            if view.read_with(cx, |app, _| app.settings_modal) {
                close(cx);
            }
        }
    }
    assert!(!root.join("yebisu-key-rows.json").exists());
    let _ = std::fs::remove_dir_all(root);
}

/// Taps a control of the band under the sheet's title, which never scrolls.
fn tap_band(cx: &mut VisualTestContext, id: &'static str) {
    let control = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
    let header = cx.debug_bounds("settings-header");
    let header = header.unwrap_or_else(|| panic!("no title"));
    assert!(control.top() >= header.bottom(), "{id} is under the title");
    cx.simulate_click(control.center(), Default::default());
    cx.run_until_parked();
}

/// Nothing to lose, no question: an untouched editor, a new key with only a
/// kind chosen, and a key that was changed and changed back.
#[gpui::test]
fn an_unchanged_key_closes_without_a_question(cx: &mut TestAppContext) {
    let root = directory("unchanged");
    let (view, cx, _replies) = opened(cx, &root);
    for out in Out::ALL {
        edit_keys(&view, cx);
        tap(cx, "key-rows-new");
        tap(cx, "key-editor-text");
        tap(cx, "key-editor-return-1");
        out.go(cx);
        assert!(arrived(&view, cx, out), "a new key: {out:?}");
        if view.read_with(cx, |app, _| app.settings_modal) {
            close(cx);
        }
    }
    edit_keys(&view, cx);
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-pick-left");
    tap(cx, "key-editor-save");
    for out in Out::ALL {
        edit_keys(&view, cx);
        tap(cx, "key-rows-edit-1000");
        tap(cx, "key-editor-mod-shift");
        tap(cx, "key-editor-mod-shift");
        out.go(cx);
        assert!(arrived(&view, cx, out), "changed back: {out:?}");
        if view.read_with(cx, |app, _| app.settings_modal) {
            close(cx);
        }
    }
    // One modifier more is a change.
    edit_keys(&view, cx);
    tap(cx, "key-rows-edit-1000");
    tap(cx, "key-editor-mod-shift");
    Out::Cancel.go(cx);
    read_the_question(cx);
    let _ = std::fs::remove_dir_all(root);
}

/// The question is about what was there when it was asked: Keep editing and
/// more typing take it back, and a double tap is no answer.
#[gpui::test]
fn the_question_about_a_key_is_asked_again_after_more_work(cx: &mut TestAppContext) {
    let root = directory("again");
    let (view, cx, _replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-text");
    type_into(&view, cx, 2, "git status");
    // Two taps at once beside the sheet: the second did not read it.
    Out::Beside.go(cx);
    Out::Beside.go(cx);
    read_the_question(cx);
    tap_band(cx, "key-editor-keep");
    assert!(cx.debug_bounds("key-editor-unsaved").is_none());
    Out::Beside.go(cx);
    read_the_question(cx);
    type_into(&view, cx, 0, "st");
    assert!(cx.debug_bounds("key-editor-unsaved").is_none(), "answered");
    Out::Beside.go(cx);
    read_the_question(cx);
    // Saving answers it too.
    tap(cx, "key-editor-save");
    assert!(cx.debug_bounds("key-editor-unsaved").is_none());
    view.read_with(cx, |app, _| {
        assert!(app.shell.frame.key_rows.custom(1000).is_some());
    });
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
    // It asks once more, as the resets do.
    tap(cx, "key-rows-replace");
    view.update(cx, |app, cx| app.poll_settings(cx));
    assert!(cx.debug_bounds("key-rows-new").is_none(), "after one tap");
    assert_eq!(read(), br#"{"version":2}"#);
    tap(cx, "key-rows-replace");
    saved(&view, cx);
    assert_ne!(read(), br#"{"version":2}"#);
    assert!(cx.debug_bounds("key-rows-new").is_some());
    // The replaced file is still there to look at.
    let aside = std::fs::read(root.join("yebisu-key-rows.damaged"));
    assert_eq!(aside.ok().as_deref(), Some(&br#"{"version":2}"#[..]));
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// "Tap again" is for the next tap only: after other work on the bar, one
/// touch on the same button must not throw that work away.
#[gpui::test]
fn a_reset_that_was_not_confirmed_is_forgotten(cx: &mut TestAppContext) {
    let root = directory("confirm");
    let (view, cx, _replies) = opened(cx, &root);
    let today = KeyRows::default().entries(Surface::Row, Zone::Keys);
    edit_keys(&view, cx);
    tap(cx, "key-rows-key-alt");
    tap(cx, "key-rows-left");
    tap(cx, "key-rows-reset");
    tap(cx, "key-rows-key-esc");
    tap(cx, "key-rows-reset");
    tap(cx, "key-rows-remove");
    tap(cx, "key-rows-reset");
    let changed = keys(&view, cx, Zone::Keys);
    assert!(changed != today && !changed.contains(&builtin("esc")));
    tap(cx, "key-rows-reset");
    assert_eq!(keys(&view, cx, Zone::Keys), today);
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// "Tap again" is for a person who read it: the second tap of a double tap
/// resets no bar, deletes no key and replaces no file.
#[gpui::test]
fn a_double_tap_does_not_answer_tap_again(cx: &mut TestAppContext) {
    let double_tap = |cx: &mut VisualTestContext, id: &'static str| {
        tap(cx, id);
        let again = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        cx.simulate_click(again.center(), Default::default());
        cx.run_until_parked();
    };
    let root = directory("double");
    let (view, cx, _replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-key-alt");
    tap(cx, "key-rows-left");
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-pick-left");
    tap(cx, "key-editor-save");
    let changed = keys(&view, cx, Zone::Keys);
    double_tap(cx, "key-rows-reset");
    assert_eq!(keys(&view, cx, Zone::Keys), changed);
    double_tap(cx, "key-rows-reset-all");
    assert_eq!(keys(&view, cx, Zone::Keys), changed);
    tap(cx, "key-rows-edit-1000");
    double_tap(cx, "key-editor-delete");
    let exists = |app: &Smoke| app.shell.frame.key_rows.custom(1000).is_some();
    assert!(view.read_with(cx, |app, _| exists(app)));
    // It still asks, and the next tap is the answer.
    tap(cx, "key-editor-delete");
    assert!(!view.read_with(cx, |app, _| exists(app)));
    saved(&view, cx);

    std::fs::write(root.join("yebisu-key-rows.json"), br#"{"version":2}"#)
        .unwrap_or_else(|error| panic!("{error}"));
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, cx| {
        app.settings = Some(host);
        cx.notify();
    });
    let refused = |app: &Smoke| {
        let host = app.settings.as_ref();
        host.is_some_and(|host| host.key_rows.refused().is_some())
    };
    wait_for(&view, cx, "refused", refused);
    double_tap(cx, "key-rows-replace");
    assert!(view.read_with(cx, |app, _| refused(app)));
    tap(cx, "key-rows-replace");
    saved(&view, cx);
    assert!(root.join("yebisu-key-rows.damaged").exists());
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// The label's field is the last thing in a long editor. The software
/// keyboard, which its tap raises, makes the sheet shorter from below; the
/// field must not go under it (here the window gets shorter).
#[gpui::test]
fn a_field_that_takes_text_stays_in_view(cx: &mut TestAppContext) {
    let root = directory("reveal");
    let (view, cx, _replies) = opened(cx, &root);
    edit_keys(&view, cx);
    tap(cx, "key-rows-new");
    tap(cx, "key-editor-label");
    let hidden = |cx: &mut VisualTestContext, id: &'static str| {
        let at = |cx: &mut VisualTestContext, id: &'static str| {
            cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"))
        };
        let (field, panel, header) = (
            at(cx, id),
            at(cx, "settings-panel"),
            at(cx, "settings-header"),
        );
        field.top() < header.bottom() || field.bottom() > panel.bottom()
    };
    assert!(!hidden(cx, "key-editor-label"), "fixture");
    cx.simulate_resize(gpui::size(px(1376.), px(480.)));
    cx.run_until_parked();
    assert!(!hidden(cx, "key-editor-label"), "under the keyboard");
    // It moves once: a person can still scroll away from it.
    let panel = cx
        .debug_bounds("settings-panel")
        .unwrap_or_else(|| panic!("no sheet"));
    cx.simulate_event(gpui::ScrollEvent {
        position: point(panel.right() - px(40.), panel.center().y),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(400.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert!(
        hidden(cx, "key-editor-label"),
        "the sheet cannot be scrolled"
    );
    let _ = std::fs::remove_dir_all(root);
}

/// Every control of the page and of the editor is inside the sheet in the
/// narrowest window, and can be reached there.
#[gpui::test]
fn every_control_is_on_the_sheet_in_a_narrow_window(cx: &mut TestAppContext) {
    let root = directory("narrow");
    let (view, cx, _replies) = opened(cx, &root);
    for width in [320., 500., 744.] {
        cx.simulate_resize(gpui::size(px(width), px(1032.)));
        cx.run_until_parked();
        edit_keys(&view, cx);
        let list = |cx: &mut VisualTestContext| {
            view.read_with(cx, |app, _| {
                app.shell.indicators.settings_content.handle().bounds()
            })
        };
        let inside = |cx: &mut VisualTestContext, ids: &[&'static str]| {
            let list = list(cx);
            for id in ids {
                let control = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
                assert!(
                    control.left() >= list.left() && control.right() <= list.right(),
                    "{width}: {id} {control:?} is outside {list:?}"
                );
            }
        };
        inside(
            cx,
            &[
                "key-rows-surface-row",
                "key-rows-surface-bar",
                "key-rows-surface-compact",
                "key-rows-left",
                "key-rows-remove",
                "key-rows-new",
                "key-rows-reset",
                "key-rows-reset-all",
            ],
        );
        let page = list(cx);
        tap_in(cx, "key-rows-surface-compact", page);
        assert_eq!(
            view.read_with(cx, |app, _| app.shell.key_rows.page.surface),
            Surface::Compact
        );
        tap_in(cx, "key-rows-new", page);
        inside(
            cx,
            &[
                "key-editor-key",
                "key-editor-text",
                "key-editor-mod-cmd",
                "key-editor-label",
                "key-editor-save",
                "key-editor-cancel",
            ],
        );
        // The question about an unsaved key, on one or two short lines.
        tap_in(cx, "key-editor-mod-shift", page);
        tap_in(cx, "key-editor-cancel", page);
        let at = |cx: &mut VisualTestContext, id: &'static str| {
            cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"))
        };
        let (panel, band) = (at(cx, "settings-panel"), at(cx, "key-editor-unsaved"));
        assert!(band.size.height <= px(150.), "{width}: {band:?}");
        for id in ["key-editor-keep", "key-editor-discard"] {
            let button = at(cx, id);
            assert_eq!(button.intersect(&panel), button, "{width}: {id}");
        }
        tap_band(cx, "key-editor-keep");
        let page = list(cx);
        tap_in(cx, "key-editor-mod-shift", page);
        tap_in(cx, "key-editor-text", page);
        inside(cx, &["key-editor-return-0", "key-editor-return-1"]);
        close(cx);
    }
    let _ = std::fs::remove_dir_all(root);
}

/// Issue 889: a row that was changed in an older version tells which keys
/// came since. It is told once: an added or a dismissed key is not new after
/// a restart.
#[gpui::test]
fn issue_889_the_page_offers_the_keys_that_came_since(cx: &mut TestAppContext) {
    use yebisu_parity::key_rows::catalog::names;
    let root = directory("new-keys");
    let old: Vec<_> = names()
        .filter(|name| !["page-up", "page-down"].contains(name))
        .collect();
    let file = serde_json::json!({
        "version": 1,
        "row": {"keys": ["esc", "ctrl", "tab", "more", "hide"], "menu": [], "offered": old}
    });
    std::fs::create_dir_all(&root).unwrap_or_else(|error| panic!("{error}"));
    std::fs::write(root.join("yebisu-key-rows.json"), file.to_string())
        .unwrap_or_else(|error| panic!("{error}"));
    let (view, cx, _replies) = opened(cx, &root);
    edit_keys(&view, cx);
    let new = |cx: &mut VisualTestContext| {
        view.read_with(cx, |app, _| app.shell.frame.key_rows.new_keys(Surface::Row))
    };
    assert_eq!(new(cx), [builtin("page-up"), builtin("page-down")]);
    let seen = cx.debug_bounds("key-rows-seen");
    let seen = seen.unwrap_or_else(|| panic!("the page does not tell"));
    // Each is on the page once, above the list of all keys.
    for id in ["key-rows-add-page-up", "key-rows-add-page-down"] {
        let key = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        assert!(key.bottom() <= seen.top(), "{id}");
    }
    tap(cx, "key-rows-add-page-up");
    assert!(keys(&view, cx, Zone::Keys).contains(&builtin("page-up")));
    tap(cx, "key-rows-seen");
    assert!(cx.debug_bounds("key-rows-seen").is_none());
    // It can still be added.
    assert!(cx.debug_bounds("key-rows-add-page-down").is_some());
    saved(&view, cx);
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    view.update(cx, |app, _| app.settings = Some(host));
    wait_for(&view, cx, "loaded again", |app| {
        app.settings
            .as_ref()
            .is_some_and(|host| host.key_rows.can_edit())
    });
    assert_eq!(new(cx), []);
    assert!(keys(&view, cx, Zone::Keys).contains(&builtin("page-up")));
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}

/// Control is pressed and then taken off the row. No key shows it any more,
/// so the next key must be a plain one.
#[gpui::test]
fn a_latch_ends_when_the_keys_change(cx: &mut TestAppContext) {
    let root = directory("latch");
    let (view, cx, replies) = opened(cx, &root);
    // A compact window keeps its row and its latch without a keyboard.
    band::set_insets(&view, cx, 0., false);
    cx.simulate_resize(gpui::size(px(340.), px(1032.)));
    cx.run_until_parked();
    let latched = |cx: &mut VisualTestContext| {
        view.read_with(cx, |app, _| app.shell.frame.key_band.is_armed())
    };
    let tap_key = |cx: &mut VisualTestContext, id: &'static str| {
        let key = cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"));
        cx.simulate_click(key.center(), Default::default());
        cx.run_until_parked();
    };
    tap_key(cx, "key-band-ctrl");
    assert!(latched(cx), "fixture");
    edit_keys(&view, cx);
    let list = view.read_with(cx, |app, _| {
        app.shell.indicators.settings_content.handle().bounds()
    });
    tap_in(cx, "key-rows-surface-compact", list);
    tap_in(cx, "key-rows-key-ctrl", list);
    tap_in(cx, "key-rows-remove", list);
    close(cx);
    assert!(cx.debug_bounds("key-band-ctrl").is_none(), "fixture");
    assert!(!latched(cx));
    let _ = (replies, std::fs::remove_dir_all(root));
}
