//! The open view in a window: tap, read, choose, leave and come back.
use super::{
    super::{kept::FileId, *},
    diff_output,
    fake::{Fake, HOST, connect, settle, window},
    list_output,
};
use crate::shell::{
    host_menus::{MenuEntry, MenuItemId, SpaceMenuItem},
    sidebar::long_press::PressedRow,
};
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use std::sync::Arc;

const CHANGES: MenuItemId = MenuItemId::Space(SpaceMenuItem::Changes);

fn row(space: &str) -> PressedRow {
    PressedRow::Space {
        host: HOST.into(),
        id: space.into(),
        name: space.into(),
    }
}

/// Long-presses the space's row and picks Changes.
pub(super) fn open(view: &Entity<Smoke>, cx: &mut VisualTestContext, space: &str) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.sidebar_long_press(row(space), point(px(10.), px(10.)));
            this.pick_long_press(CHANGES, window, cx)
                .unwrap_or_else(|error| panic!("{error}"));
        })
    });
    cx.run_until_parked();
}

pub(super) fn close(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |this, cx| this.close_changes(window, cx)));
    cx.run_until_parked();
}

pub(super) fn tap(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"));
    cx.simulate_click(bounds.center(), Modifiers::default());
    cx.run_until_parked();
}

pub(super) fn drawn(cx: &mut VisualTestContext, selector: &'static str) -> bool {
    cx.debug_bounds(selector).is_some()
}

fn host() -> Fake {
    let fake = Fake::default();
    let mut state = fake.state();
    state.answers.extend([
        (
            "/w/a".into(),
            list_output(
                "/w/a",
                &[("/w/a", "", b" M one.rs\0 M two.rs\0 M three.rs\0")],
                false,
            ),
        ),
        (
            "/w/b".into(),
            list_output("/w/b", &[("/w/b", "", b"?? b.ts\0")], false),
        ),
        (
            "three.rs".into(),
            diff_output("diff", false, b"@@ -1 +1 @@\n-let a = 0;\n+let a = 1;\n"),
        ),
        ("b.ts".into(), diff_output("new", false, b"let b = 2\n")),
    ]);
    drop(state);
    fake
}

fn kept_diff(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Arc<diff::Diff> {
    view.update(cx, |this, _| {
        let kept = this.shell.changes.shown();
        kept.and_then(|kept| kept.diff.clone())
            .unwrap_or_else(|| panic!("no difference is shown"))
    })
}

fn chosen(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<FileId> {
    view.update(cx, |this, _| this.shell.changes.shown()?.selected.clone())
}

fn three() -> FileId {
    FileId {
        top: b"/w/a".to_vec(),
        path: b"three.rs".to_vec(),
    }
}

/// Row 0 is the repository; the third file is row 3.
fn open_third_file(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    open(view, cx, "w1");
    settle(view, cx);
    tap(cx, "changes-file-3");
    settle(view, cx);
    assert!(drawn(cx, "changes-diff") && drawn(cx, "changes-line-2"));
}

/// The host is not asked before the tap, nor on a timer after the answer.
#[gpui::test]
fn the_host_is_asked_only_after_a_tap(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    settle(&view, cx);
    assert!(fake.state().asked.is_empty());
    open_third_file(&view, cx);
    for _ in 0..50 {
        view.update(cx, |this, cx| this.poll_changes(cx));
    }
    cx.run_until_parked();
    assert_eq!(fake.state().asked, ["list /w/a", "diff three.rs"]);
}

/// Coming back to a space, the very first frame has its file's difference,
/// while the host has not answered yet.
#[gpui::test]
fn issue_1464_the_chosen_file_is_back_in_the_first_frame(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    open_third_file(&view, cx);
    let before = kept_diff(&view, cx);
    close(&view, cx);
    open(&view, cx, "w2");
    settle(&view, cx);
    assert_eq!(
        chosen(&view, cx),
        None,
        "the other space has its own choice"
    );
    assert!(!drawn(cx, "changes-diff"));
    tap(cx, "changes-file-1");
    settle(&view, cx);
    close(&view, cx);
    let asked = fake.state().asked.len();
    fake.state().hold = true;
    open(&view, cx, "w1");
    // One frame, no answer: everything is there and nothing says "Reading".
    assert_eq!(chosen(&view, cx), Some(three()));
    assert!(Arc::ptr_eq(&before, &kept_diff(&view, cx)));
    assert!(drawn(cx, "changes-diff") && drawn(cx, "changes-file-3"));
    assert!(!drawn(cx, "changes-reading") && !drawn(cx, "changes-waiting"));
    // The same answer again replaces nothing on screen.
    fake.wait_asked(asked + 1);
    fake.state().hold = false;
    settle(&view, cx);
    assert!(Arc::ptr_eq(&before, &kept_diff(&view, cx)));
    // A newer one does, and the file stays chosen.
    fake.state().answers.insert(
        "three.rs".into(),
        diff_output("diff", false, b"@@ -1 +1 @@\n-let a = 0;\n+let a = 9;\n"),
    );
    tap(cx, "changes-refresh");
    settle(&view, cx);
    assert_eq!(kept_diff(&view, cx).lines[2].text, "let a = 9;");
    assert_eq!(chosen(&view, cx), Some(three()));
}

#[gpui::test]
fn issue_1464_a_file_without_changes_is_let_go(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    open_third_file(&view, cx);
    fake.state().answers.insert(
        "/w/a".into(),
        list_output("/w/a", &[("/w/a", "", b" M one.rs\0")], false),
    );
    tap(cx, "changes-refresh");
    settle(&view, cx);
    assert_eq!(chosen(&view, cx), None);
    assert!(!drawn(cx, "changes-diff"));
}

/// An answer read under another boot, or for a space that is gone, is not
/// shown as this space's.
#[gpui::test]
fn a_late_answer_of_another_boot_or_space_is_refused(cx: &mut TestAppContext) {
    for case in ["boot", "space", "host"] {
        let fake = host();
        fake.state().hold = true;
        let (view, cx) = window(&mut *cx, &fake);
        open(&view, cx, "w2");
        fake.wait_asked(1);
        assert!(drawn(cx, "changes-reading"));
        view.update(cx, |this, _| match case {
            "boot" => connect(this, "boot-2"),
            "space" => {
                this.shell
                    .changes
                    .open
                    .as_mut()
                    .unwrap_or_else(|| panic!("open"))
                    .key
                    .space = "w9".into();
            }
            _ => this.terminal.reconnect.target = "other".into(),
        });
        fake.state().hold = false;
        settle(&view, cx);
        view.update(cx, |this, _| {
            let state = &this.shell.changes;
            assert_eq!(state.list_error, Some(Error::Stale), "{case}");
            assert!(
                state.shown().is_none_or(|kept| kept.listing.is_none()),
                "{case}"
            );
        });
    }
}

/// The same for one file's difference, asked before the host restarted.
#[gpui::test]
fn a_late_difference_of_another_boot_is_refused(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    open(&view, cx, "w1");
    settle(&view, cx);
    fake.state().hold = true;
    tap(cx, "changes-file-3");
    fake.wait_asked(2);
    view.update(cx, |this, _| connect(this, "boot-2"));
    fake.state().hold = false;
    settle(&view, cx);
    view.update(cx, |this, _| {
        let state = &this.shell.changes;
        assert_eq!(state.file_error, Some(Error::Stale));
        assert!(state.shown().is_some_and(|kept| kept.diff.is_none()));
    });
}

/// Closing stops the command; its answer, if any, changes nothing.
#[gpui::test]
fn closing_and_stop_cancel_the_command(cx: &mut TestAppContext) {
    let fake = host();
    fake.state().hold = true;
    let (view, cx) = window(cx, &fake);
    let stopped = |count: usize| {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while fake.state().stopped < count {
            assert!(std::time::Instant::now() < deadline, "still running");
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
    };
    open(&view, cx, "w1");
    fake.wait_asked(1);
    close(&view, cx);
    stopped(1);
    assert!(!drawn(cx, "changes"));
    open(&view, cx, "w1");
    fake.wait_asked(2);
    // The header's button is Stop while the host is asked.
    tap(cx, "changes-refresh");
    stopped(2);
    view.update(cx, |this, _| assert!(!this.shell.changes.busy()));
}

/// Failures are said, and what was read before stays.
#[gpui::test]
fn a_failure_is_said_beside_what_was_read(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    open_third_file(&view, cx);
    fake.state().answers.clear();
    tap(cx, "changes-refresh");
    settle(&view, cx);
    assert!(drawn(cx, "changes-error"));
    assert!(drawn(cx, "changes-diff") && drawn(cx, "changes-file-3"));
}

/// A narrow window shows the files, then the file with a way back.
#[gpui::test]
fn a_narrow_window_shows_one_part_at_a_time(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    cx.simulate_resize(gpui::size(px(390.), px(800.)));
    open(&view, cx, "w1");
    settle(&view, cx);
    assert!(drawn(cx, "changes-close"));
    tap(cx, "changes-file-3");
    settle(&view, cx);
    assert!(drawn(cx, "changes-diff") && !drawn(cx, "changes-file-3"));
    tap(cx, "changes-files");
    assert!(drawn(cx, "changes-file-3") && !drawn(cx, "changes-diff"));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!drawn(cx, "changes"));
}

/// Changes is one row of the space's menu, for any space of the selected
/// host, and off with a reason where no folder is known.
#[gpui::test]
fn the_menu_row_needs_a_known_folder(cx: &mut TestAppContext) {
    let fake = host();
    let (view, cx) = window(cx, &fake);
    let entry = |this: &mut Smoke, space: &str| -> MenuEntry {
        this.sidebar_long_press(row(space), point(px(10.), px(10.)));
        let menu = this.shell.sidebar.long_press.take();
        let mut found = menu
            .map(|menu| menu.entries)
            .unwrap_or_default()
            .into_iter()
            .filter(|entry| entry.item == CHANGES);
        let only = found.next().unwrap_or_else(|| panic!("no Changes row"));
        assert!(found.next().is_none());
        only
    };
    view.update(cx, |this, _| {
        assert!(entry(this, "w1").enabled);
        assert!(entry(this, "w2").enabled, "a space that is not open");
        for folder in ["", "relative", "/a\0b"] {
            let mut snapshot = snapshot(&this.terminal.live)
                .cloned()
                .unwrap_or_else(|| panic!("snapshot"));
            snapshot.workspaces[1].new_workspace_cwd = folder.into();
            this.terminal
                .live
                .apply(sheprd_client::ClientEvent::Snapshot(Arc::new(snapshot)));
            let refused = entry(this, "w2");
            assert!(!refused.enabled);
            assert_eq!(refused.reason, Some(NO_SPACE_FOLDER), "{folder:?}");
        }
    });
}
