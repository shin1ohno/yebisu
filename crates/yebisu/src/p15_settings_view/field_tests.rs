//! The Settings file path field, in the Settings sheet over a connected
//! terminal. The settings root is the process's, so each test runs alone in
//! a child process.
use super::*;
use crate::{
    hosts::Store,
    input_port::tests::support::{self, Desk},
};
use gpui::{AppLifecyclePhase, EntityInputHandler, TestAppContext, size};
use std::{fs, path::PathBuf};

const PATH: &str = "host-settings-path";
const HOST: &str = "qa@localhost:2222";

/// Whether this is the child process of `test`; else it was run and passed.
fn alone(test: &str) -> bool {
    const CHILD: &str = "YEBISU_PATH_FIELD_CHILD";
    if std::env::var_os(CHILD).is_some() {
        return true;
    }
    let executable = std::env::current_exe().unwrap_or_else(|e| panic!("test executable: {e}"));
    let status = std::process::Command::new(executable)
        .args(["--exact", &format!("{}::{test}", module())])
        .env(CHILD, "1")
        .status();
    assert!(status.is_ok_and(|status| status.success()), "{test}");
    false
}

/// This module as the test runner names it.
fn module() -> &'static str {
    let path = module_path!();
    path.split_once("::").map_or(path, |(_, module)| module)
}

struct Root(PathBuf);

impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// As `editor`, with the path field tapped.
fn path_field(cx: &mut TestAppContext) -> (Desk<'_>, Root) {
    let (mut desk, root) = editor(cx);
    desk.click_on(PATH);
    (desk, root)
}

/// Settings › Appearance of a saved host over its terminal.
fn editor(cx: &mut TestAppContext) -> (Desk<'_>, Root) {
    let root = std::env::temp_dir().join(format!("p15-path-field-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    let store = Store { root: root.clone() };
    assert!(store.save_with_name(HOST, None).is_ok());
    match crate::p15_settings_view::TEST_ROOT.lock() {
        Ok(mut selected) => *selected = Some(root.clone()),
        Err(error) => panic!("root lock: {error}"),
    }
    let mut desk = support::terminal(cx);
    desk.update(|this, window, cx| {
        this.terminal.reconnect.target = HOST.into();
        this.settings_page = Page::Appearance;
        this.begin_settings_modal(window, cx);
    });
    (desk, Root(root))
}

fn text(desk: &mut Desk<'_>) -> Option<String> {
    desk.update(|this, _, _| this.field_text(field::SETTINGS_PATH).map(str::to_owned))
}

/// Typing edits the draft; Escape and Return keep the field and Settings.
#[gpui::test]
fn typing_edits_the_draft_and_escape_keeps_settings(cx: &mut TestAppContext) {
    if !alone("typing_edits_the_draft_and_escape_keeps_settings") {
        return;
    }
    let (mut desk, _root) = path_field(cx);
    desk.insert("/tmp/a  b-c");
    desk.press("left");
    desk.press("x");
    desk.press("escape");
    desk.press("enter");
    desk.press("y");
    assert_eq!(text(&mut desk).as_deref(), Some("/tmp/a  b-xyc"));
    desk.update(|this, _, _| {
        assert!(this.settings_modal, "Escape closed Settings");
        assert_eq!(this.host_entry_path(), "/tmp/a  b-xyc");
        assert!(!this.host_entry_invalid);
    });
}

/// The editor opens with Settings, and with the page that has it. The field
/// has no cursor before it is tapped: the software keyboard would come up over
/// the sheet, a key would change the path, and Escape would not close Settings.
#[gpui::test]
fn the_cursor_waits_for_a_tap_on_the_path(cx: &mut TestAppContext) {
    if !alone("the_cursor_waits_for_a_tap_on_the_path") {
        return;
    }
    let (mut desk, _root) = editor(cx);
    let untouched = |desk: &mut Desk<'_>, what: &str| {
        desk.frames();
        assert!(desk.cx.debug_bounds(PATH).is_some(), "{what}: no editor");
        assert!(!desk.accepts(), "{what}: the keyboard comes up");
        desk.press("q");
        desk.insert("q");
        assert_eq!(text(desk).as_deref(), Some(""), "{what}");
        desk.update(|this, _, _| {
            assert!(!this.field_has_cursor(field::SETTINGS_PATH), "{what}");
        });
    };
    untouched(&mut desk, "with Settings");
    desk.press("escape");
    assert!(!desk.update(|this, _, _| this.settings_modal));
    desk.update(|this, window, cx| {
        this.settings_page = Page::General;
        this.begin_settings_modal(window, cx);
    });
    desk.update(|this, _, cx| {
        this.settings_page = Page::Appearance;
        cx.notify();
    });
    untouched(&mut desk, "with its page");
    desk.click_on(PATH);
    assert!(desk.accepts());
    desk.press("q");
    assert_eq!(text(&mut desk).as_deref(), Some("q"));
    assert_eq!(desk.received(), [""; 0]);
}

/// Nothing is saved or read from half a composition, and its offsets are
/// UTF-16.
#[gpui::test]
fn a_composition_in_the_path_waits(cx: &mut TestAppContext) {
    if !alone("a_composition_in_the_path_waits") {
        return;
    }
    let (mut desk, _root) = path_field(cx);
    desk.insert("/tmp/");
    desk.mark("変😀中");
    desk.update(|this, window, cx| {
        assert!(this.host_entry_marked());
        assert_eq!(this.marked_text_range(window, cx), Some(5..9));
        assert_eq!(this.host_entry_path(), "/tmp/変😀中");
    });
    desk.insert("変");
    desk.update(|this, _, _| {
        assert!(!this.host_entry_marked());
        assert_eq!(this.host_entry_path(), "/tmp/変");
    });
}

/// A text the field cannot take leaves it as it was, says so, and nothing is
/// saved until the person edits the path.
#[gpui::test]
fn a_refused_text_makes_the_entry_invalid(cx: &mut TestAppContext) {
    if !alone("a_refused_text_makes_the_entry_invalid") {
        return;
    }
    let (mut desk, _root) = path_field(cx);
    desk.insert("/tmp");
    for refused in ["x".repeat(4096), "two\nlines".to_owned()] {
        desk.insert(&refused);
        assert_eq!(text(&mut desk).as_deref(), Some("/tmp"));
        assert!(desk.notice().is_some(), "refused in silence");
        desk.update(|this, _, _| assert!(this.host_entry_invalid));
        desk.press("a");
        desk.press("backspace");
        desk.update(|this, _, _| assert!(!this.host_entry_invalid));
    }
}

/// A composition in the path when Settings closes ends with it: what UIKit
/// still says about it goes nowhere, and the next key is the terminal's,
/// without a tap.
#[gpui::test]
fn closing_a_marked_field_drops_its_late_commit_and_types_on(cx: &mut TestAppContext) {
    if !alone("closing_a_marked_field_drops_its_late_commit_and_types_on") {
        return;
    }
    let (mut desk, _root) = path_field(cx);
    desk.mark("変😀中");
    desk.update(|this, window, cx| {
        this.end_settings_modal(window, cx);
        // Before UIKit heard that the field is gone.
        this.replace_text_in_range(None, "変😀中", window, cx);
    });
    desk.press("f");
    desk.insert("resh");
    assert_eq!(desk.received().concat(), "w1:p1:fw1:p1:resh");
}

/// A connection that is lost, or a look at another app, threw away the path
/// that was being typed and took the cursor out of the field. Another host
/// has a path of its own.
#[gpui::test]
fn a_typed_path_stays_until_another_host_is_shown(cx: &mut TestAppContext) {
    if !alone("a_typed_path_stays_until_another_host_is_shown") {
        return;
    }
    let (mut desk, _root) = path_field(cx);
    desk.insert("/tmp/typed");
    let typed = |desk: &mut Desk<'_>, what: &str| {
        desk.frames();
        assert_eq!(text(desk).as_deref(), Some("/tmp/typed"), "{what}");
        desk.update(|this, _, _| {
            assert!(this.field_has_cursor(field::SETTINGS_PATH), "{what}");
            assert_eq!(this.host_entry_path(), "/tmp/typed", "{what}");
        });
    };
    desk.update(|this, _, cx| {
        this.terminal.live.connected = false;
        cx.notify();
    });
    typed(&mut desk, "disconnected");
    for phase in [AppLifecyclePhase::Inactive, AppLifecyclePhase::Active] {
        desk.update(|this, _, cx| this.host_entry_lifecycle(phase, cx));
        typed(&mut desk, "away and back");
    }
    desk.insert("/on");
    assert_eq!(text(&mut desk).as_deref(), Some("/tmp/typed/on"));
    desk.update(|this, _, cx| {
        this.terminal.reconnect.target = "user@another".into();
        cx.notify();
    });
    desk.frames();
    assert_eq!(text(&mut desk).as_deref(), Some(""));
}

/// AGENTS.md: the candidate window and the drawing share coordinates, also
/// when a long path scrolled.
#[gpui::test]
fn candidate_bounds_follow_the_scrolled_caret(cx: &mut TestAppContext) {
    if !alone("candidate_bounds_follow_the_scrolled_caret") {
        return;
    }
    let (mut desk, _root) = path_field(cx);
    let path = format!("/tmp/{}", "x".repeat(400));
    let length = path.encode_utf16().count();
    desk.insert(&path);
    let drawn = desk
        .cx
        .debug_bounds(PATH)
        .unwrap_or_else(|| panic!("no path field"));
    desk.update(|this, window, cx| {
        let caret = this
            .bounds_for_range(length..length, drawn, window, cx)
            .unwrap_or_else(|| panic!("no caret bounds"));
        assert!(caret.left() >= drawn.left() && caret.right() <= drawn.right());
        let first = this
            .bounds_for_range(0..1, drawn, window, cx)
            .unwrap_or_else(|| panic!("no bounds of the start"));
        assert!(first.left() < drawn.left(), "it did not scroll");
        assert_eq!(first.size, size(first.size.width, caret.size.height));
        assert_eq!(
            this.character_index_for_point(caret.origin, window, cx),
            Some(length)
        );
    });
}
