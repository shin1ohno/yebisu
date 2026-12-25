//! Issue 62: a person chooses lines of a difference with a finger or a
//! pointer and copies the code.
use super::{
    diff_output,
    fake::{Fake, settle, window},
    list_output,
    view::{close, drawn, open, tap},
};
use crate::app::Smoke;
use gpui::{
    Bounds, ClipboardItem, Entity, Modifiers, MouseButton, Pixels, Point, ScrollDelta, ScrollEvent,
    TestAppContext, TouchEvent, TouchId, TouchPhase, VisualTestContext, point, px, size,
};
use std::time::Duration;

/// Row 0 is a place, 5 another, 8 the note about the missing line end.
const PATCH: &[u8] =
    "@@ -1,3 +1,3 @@\n fn main() {\n-    let a = 0;\n+\tlet a = \"日本語\";  \n }\n\
@@ -20,1 +20,2 @@\n // keep\n+let x = 1;\n\\ No newline at end of file\n"
        .as_bytes();
const BEFORE: &str = "what was copied before";

fn row(cx: &mut VisualTestContext, index: usize) -> Bounds<Pixels> {
    let name: &'static str = format!("changes-line-{index}").leak();
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} is not drawn"))
}

/// A place on row `index`, inside the list.
fn on(cx: &mut VisualTestContext, index: usize) -> Point<Pixels> {
    let row = row(cx, index);
    point(row.left() + px(100.), row.center().y)
}

fn clipboard(cx: &VisualTestContext) -> String {
    cx.read_from_clipboard()
        .and_then(|item| item.text())
        .unwrap_or_default()
}

/// The space `w1` with `patch` as the difference of its first file, chosen.
fn showing<'a>(
    cx: &'a mut TestAppContext,
    kind: &str,
    patch: &[u8],
) -> (Fake, Entity<Smoke>, &'a mut VisualTestContext) {
    let fake = Fake::default();
    fake.state().answers.extend([
        (
            "/w/a".into(),
            list_output("/w/a", &[("/w/a", "", b" M one.rs\0 M two.rs\0")], false),
        ),
        ("one.rs".into(), diff_output(kind, false, patch)),
        ("two.rs".into(), diff_output("diff", false, PATCH)),
    ]);
    let (view, cx) = window(cx, &fake);
    open(&view, cx, "w1");
    settle(&view, cx);
    tap(cx, "changes-file-1");
    settle(&view, cx);
    cx.write_to_clipboard(ClipboardItem::new_string(BEFORE.into()));
    (fake, view, cx)
}

fn press(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
}

fn drag_to(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_move(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn release(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

/// A pointer's press on row `from`, drawn to row `to`.
fn choose(cx: &mut VisualTestContext, from: usize, to: usize) {
    let (start, end) = (on(cx, from), on(cx, to) + point(px(20.), px(0.)));
    press(cx, start);
    drag_to(cx, end);
    release(cx, end);
}

fn touch(cx: &mut VisualTestContext, phase: TouchPhase, at: Point<Pixels>) {
    cx.simulate_event(TouchEvent {
        id: TouchId(62),
        phase,
        position: at,
        predicted_position: None,
        force: None,
    });
    cx.run_until_parked();
}

fn hold(cx: &mut VisualTestContext, at: Point<Pixels>) {
    touch(cx, TouchPhase::Started, at);
    cx.executor().advance_clock(Duration::from_millis(501));
    cx.run_until_parked();
}

fn finger_tap(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    touch(cx, TouchPhase::Started, at);
    touch(cx, TouchPhase::Ended, at);
}

/// How many lines Copy would take.
fn lines(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |this, _| {
        this.changes_copied().map_or(0, |copied| copied.lines)
    })
}

fn notes(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> (bool, bool, bool) {
    view.read_with(cx, |this, _| {
        let copied = this.changes_copied().unwrap_or_default();
        (copied.signs, copied.hidden, copied.cut)
    })
}

#[gpui::test]
fn issue_62_a_pointer_copies_an_added_line_without_its_sign(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "diff", PATCH);
    assert!(!drawn(cx, "changes-bar"));
    // A press alone chooses nothing, and shows nothing.
    let at = on(cx, 7);
    press(cx, at);
    drag_to(cx, at + point(px(2.), px(0.)));
    release(cx, at);
    assert!(!drawn(cx, "changes-bar"));
    // From the line's first column to its end.
    let line = row(cx, 7);
    let start = point(line.left() + px(70.), line.center().y);
    press(cx, start);
    drag_to(cx, start + point(px(90.), px(0.)));
    assert_eq!(lines(&view, cx), 1);
    assert!(!drawn(cx, "changes-bar"), "in the way of the drag");
    release(cx, start + point(px(90.), px(0.)));
    assert!(drawn(cx, "changes-bar") && !drawn(cx, "changes-bar-notes"));
    assert_eq!(clipboard(cx), BEFORE, "copied without Copy");
    tap(cx, "changes-copy");
    assert_eq!(clipboard(cx), "let x = 1;");
    assert!(!drawn(cx, "changes-bar"), "Copy is done");
    assert!(drawn(cx, "changes-diff"));
}

/// One version's lines are its code. Added and removed lines together keep
/// git's signs. Places and the app's notes are never copied, and the end of
/// the file gets no line break.
#[gpui::test]
fn issue_62_the_kinds_of_lines_decide_about_the_signs(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "diff", PATCH);
    let added = "\tlet a = \"日本語\";  ";
    for (from, to, want, signs) in [
        (2, 2, "    let a = 0;".to_owned(), false),
        (1, 2, "fn main() {\n    let a = 0;".into(), false),
        (3, 4, format!("{added}\n}}"), false),
        // Upwards, over the place of the next part.
        (7, 3, format!("{added}\n}}\n// keep\nlet x = 1;"), false),
        (0, 1, "fn main() {".into(), false),
        (7, 8, "let x = 1;".into(), false),
        (
            0,
            8,
            format!(" fn main() {{\n-    let a = 0;\n+{added}\n }}\n // keep\n+let x = 1;"),
            true,
        ),
    ] {
        choose(cx, from, to);
        assert_eq!(notes(&view, cx), (signs, false, false), "{from} to {to}");
        assert_eq!(drawn(cx, "changes-bar-notes"), signs, "{from} to {to}");
        cx.simulate_keystrokes("cmd-c");
        cx.run_until_parked();
        assert_eq!(clipboard(cx), want, "{from} to {to}");
        assert!(!drawn(cx, "changes-bar"), "{from} to {to}");
    }
    // A place or a note alone is nothing to copy.
    cx.write_to_clipboard(ClipboardItem::new_string(BEFORE.into()));
    for at in [0, 8] {
        choose(cx, at, at);
        assert!(!drawn(cx, "changes-bar"), "{at}");
        cx.simulate_keystrokes("cmd-c");
        assert_eq!(clipboard(cx), BEFORE, "{at}");
    }
}

/// Only Command-C copies.
#[gpui::test]
fn issue_62_other_keys_copy_nothing(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "diff", PATCH);
    choose(cx, 1, 3);
    cx.simulate_keystrokes("c ctrl-c alt-cmd-c enter");
    assert_eq!(clipboard(cx), BEFORE);
    assert_eq!(lines(&view, cx), 3);
}

#[gpui::test]
fn issue_62_a_held_finger_chooses_and_a_tap_copies(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "diff", PATCH);
    let (from, to) = (on(cx, 3), on(cx, 6));
    hold(cx, from);
    assert_eq!(lines(&view, cx), 1, "the line under the finger");
    touch(cx, TouchPhase::Moved, to);
    assert_eq!(lines(&view, cx), 3);
    assert!(!drawn(cx, "changes-bar"), "under the finger");
    touch(cx, TouchPhase::Ended, to);
    assert!(drawn(cx, "changes-bar"));
    finger_tap(cx, "changes-copy");
    assert_eq!(clipboard(cx), "\tlet a = \"日本語\";  \n}\n// keep");
    assert!(!drawn(cx, "changes-bar"));
    // Held on one line and lifted: that line.
    hold(cx, from);
    touch(cx, TouchPhase::Ended, from);
    assert_eq!(lines(&view, cx), 1);
    // A touch the system took away chose nothing.
    hold(cx, from);
    touch(cx, TouchPhase::Cancelled, from);
    assert_eq!(lines(&view, cx), 0);
}

fn long_file(count: usize) -> Vec<u8> {
    (0..count)
        .flat_map(|line| format!("line {line}\n").into_bytes())
        .collect()
}

fn offset(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Pixels {
    view.read_with(cx, |this, _| {
        let kept = this.shell.changes.shown();
        let kept = kept.unwrap_or_else(|| panic!("closed"));
        kept.diff_scroll.0.borrow().base_handle.offset().y
    })
}

/// A finger that moves at once scrolls, and a tap does nothing at all.
#[gpui::test]
fn issue_62_a_finger_that_scrolls_chooses_nothing(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "new", &long_file(200));
    let (from, to) = (on(cx, 20), on(cx, 5));
    touch(cx, TouchPhase::Started, from);
    for step in 1..=10 {
        touch(
            cx,
            TouchPhase::Moved,
            from + (to - from) * (step as f32 / 10.),
        );
        assert_eq!(lines(&view, cx), 0);
    }
    touch(cx, TouchPhase::Ended, to);
    assert!(offset(&view, cx) < px(-100.), "it did not scroll");
    assert_eq!(lines(&view, cx), 0);
    // The first tap only stops the list, which still runs on.
    for _ in 0..2 {
        finger_tap(cx, "changes-line-20");
        assert_eq!(lines(&view, cx), 0);
    }
    assert!(!drawn(cx, "changes-bar"));
}

/// A drag that goes past the edge takes the list along to its last line, and
/// one that rests near the edge without having moved does not.
#[gpui::test]
fn issue_62_a_drag_at_the_edge_scrolls(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "new", &long_file(200));
    let list = cx
        .debug_bounds("changes-diff")
        .unwrap_or_else(|| panic!("no list"));
    let poll = |cx: &mut VisualTestContext, times: usize| {
        for _ in 0..times {
            view.update(cx, |this, cx| this.poll_changes(cx));
            cx.run_until_parked();
        }
    };
    let edge = point(list.left() + px(100.), list.bottom() - px(5.));
    hold(cx, edge);
    poll(cx, 10);
    assert_eq!((lines(&view, cx), offset(&view, cx)), (1, px(0.)));
    touch(cx, TouchPhase::Ended, edge);
    // A pointer below the whole window.
    let start = on(cx, 2);
    press(cx, start);
    drag_to(cx, point(start.x, list.bottom() + px(500.)));
    let first = lines(&view, cx);
    poll(cx, 1);
    let next = lines(&view, cx);
    assert!(first < next && next <= first + 4, "{first}, {next}");
    poll(cx, 100);
    assert_eq!(lines(&view, cx), 198);
    // And back to the top, over the line it began on.
    drag_to(cx, point(start.x, list.top() - px(500.)));
    poll(cx, 100);
    assert_eq!((lines(&view, cx), offset(&view, cx)), (3, px(0.)));
    release(cx, start);
    poll(cx, 5);
    assert_eq!((lines(&view, cx), offset(&view, cx)), (3, px(0.)));
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx), "line 0\nline 1\nline 2");
}

/// A wheel moves the rows under a pointer that rests; a selection that is
/// made keeps its lines, on the screen or not.
#[gpui::test]
fn issue_62_a_wheel_scrolls_during_a_drag(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "new", &long_file(200));
    let (start, end) = (on(cx, 4), on(cx, 10));
    let wheel = |cx: &mut VisualTestContext, rows: f32| {
        cx.simulate_event(ScrollEvent {
            position: end,
            delta: ScrollDelta::Pixels(point(px(0.), px(-20. * rows))),
            ..Default::default()
        });
        view.update(cx, |this, cx| this.poll_changes(cx));
        cx.run_until_parked();
    };
    press(cx, start);
    drag_to(cx, end);
    assert_eq!(lines(&view, cx), 7);
    wheel(cx, 10.);
    assert_eq!(lines(&view, cx), 17);
    release(cx, end);
    wheel(cx, 100.);
    assert!(!drawn(cx, "changes-line-4"), "it did not scroll");
    assert_eq!(lines(&view, cx), 17);
    assert!(drawn(cx, "changes-bar"));
}

/// Escape and Cancel end the selection and leave the view open; so does a
/// tap on the lines.
#[gpui::test]
fn issue_62_escape_cancel_and_a_tap_end_the_selection(cx: &mut TestAppContext) {
    let (_fake, view, cx) = showing(cx, "diff", PATCH);
    for how in ["escape", "cancel", "tap"] {
        choose(cx, 1, 3);
        assert_eq!(lines(&view, cx), 3, "{how}");
        match how {
            "escape" => cx.simulate_keystrokes("escape"),
            "cancel" => finger_tap(cx, "changes-deselect"),
            _ => finger_tap(cx, "changes-line-1"),
        }
        cx.run_until_parked();
        assert_eq!(lines(&view, cx), 0, "{how}");
        assert!(!drawn(cx, "changes-bar"), "{how}");
        assert!(drawn(cx, "changes-diff"), "{how}: closed the view");
    }
    assert_eq!(clipboard(cx), BEFORE);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!drawn(cx, "changes"), "without one Escape closes the view");
}

/// Rows are numbers: they mean nothing in another difference.
#[gpui::test]
fn issue_62_another_difference_ends_the_selection(cx: &mut TestAppContext) {
    let (fake, view, cx) = showing(cx, "diff", PATCH);
    // The same answer again is the same difference.
    choose(cx, 1, 3);
    tap(cx, "changes-refresh");
    settle(&view, cx);
    assert_eq!(lines(&view, cx), 3);
    // Another file with the very same lines.
    tap(cx, "changes-file-2");
    settle(&view, cx);
    assert!(drawn(cx, "changes-line-3"));
    assert_eq!(lines(&view, cx), 0, "another file");
    // A newer difference, while a pointer is still choosing.
    let (start, end) = (on(cx, 1), on(cx, 3));
    press(cx, start);
    drag_to(cx, end);
    assert_eq!(lines(&view, cx), 3);
    fake.state().answers.insert(
        "two.rs".into(),
        diff_output("diff", false, b"@@ -1,1 +1,3 @@\n a\n+b\n+rm -rf /\n"),
    );
    view.update(cx, |this, cx| this.refresh_changes(cx));
    settle(&view, cx);
    assert_eq!(lines(&view, cx), 0, "a newer difference");
    drag_to(cx, start);
    release(cx, start);
    assert_eq!(lines(&view, cx), 0, "the old press goes on");
    // The view closed and opened again.
    choose(cx, 1, 2);
    assert_eq!(lines(&view, cx), 2);
    close(&view, cx);
    open(&view, cx, "w1");
    assert!(drawn(cx, "changes-line-2"));
    assert_eq!(lines(&view, cx), 0, "reopened");
    cx.simulate_keystrokes("cmd-c");
    assert_eq!(clipboard(cx), BEFORE);
}

/// Host text can hide characters and hide text behind a cut end. Both are in
/// the copy, as the view marks both, and the bar says so before Copy.
#[gpui::test]
fn issue_62_the_bar_tells_what_the_lines_do_not_show(cx: &mut TestAppContext) {
    let long = format!("{}tail", "x".repeat(1_000));
    let file = format!("plain\na\u{202e}b\n{long}\n");
    let (_fake, view, cx) = showing(cx, "new", file.as_bytes());
    for (at, want, says) in [
        (0, "plain", (false, false, false)),
        (1, "a\u{202e}b", (false, true, false)),
        (2, long.as_str(), (false, false, true)),
    ] {
        choose(cx, at, at);
        assert_eq!(notes(&view, cx), says, "{at}");
        assert_eq!(drawn(cx, "changes-bar-notes"), at > 0, "{at}");
        tap(cx, "changes-copy");
        assert_eq!(clipboard(cx), want, "{at}");
    }
}

/// The bar fits a narrow window with everything it can say, and is not over
/// the chosen lines where there is room beside them.
#[gpui::test]
fn issue_62_the_bar_fits_a_compact_window(cx: &mut TestAppContext) {
    let mut patch = b"@@ -1,30 +1,30 @@\n".to_vec();
    for line in 0..30 {
        let long = "x".repeat(500);
        patch.extend(format!("-{line}\u{202e}\n+{line}{long}\n").bytes());
    }
    let (_fake, view, cx) = showing(cx, "diff", &patch);
    cx.simulate_resize(size(px(320.), px(700.)));
    cx.run_until_parked();
    let list = cx
        .debug_bounds("changes-diff")
        .unwrap_or_else(|| panic!("no list"));
    let last = (0..60)
        .take_while(|index| {
            let name: &'static str = format!("changes-line-{index}").leak();
            cx.debug_bounds(name)
                .is_some_and(|row| row.bottom() <= list.bottom())
        })
        .count()
        - 1;
    for (from, to, at_top) in [(1, 4, false), (last - 3, last, true), (1, last, false)] {
        choose(cx, from, to);
        assert_eq!(notes(&view, cx), (true, true, true));
        let bar = cx
            .debug_bounds("changes-bar")
            .unwrap_or_else(|| panic!("no bar"));
        assert!(bar.union(&list) == list, "{bar:?} in {list:?}");
        for part in ["changes-copy", "changes-bar-notes", "changes-deselect"] {
            let part_bounds = cx
                .debug_bounds(part)
                .unwrap_or_else(|| panic!("{part} is not drawn"));
            assert!(
                part_bounds.union(&bar) == bar,
                "{part}: {part_bounds:?} in {bar:?}"
            );
        }
        assert_eq!(bar.center().y < list.center().y, at_top, "{from} to {to}");
        if to < last || from > 1 {
            let (first, end) = (row(cx, from), row(cx, to));
            assert!(
                bar.bottom() <= first.top() || bar.top() >= end.bottom(),
                "over the lines: {bar:?}"
            );
        }
        finger_tap(cx, "changes-deselect");
    }
}
