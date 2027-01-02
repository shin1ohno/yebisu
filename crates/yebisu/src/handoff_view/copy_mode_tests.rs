//! Copy mode by the keys of a hardware keyboard, through GPUI's dispatch.
use super::*;
use crate::{
    core_mock::{Host, history::Store},
    find::core_find::tests::{printed, settle, shown},
    handoff_view::touch_selection_fixture::{Wire, clipboard, connected, ready, received},
};
use gpui::{
    Entity, KeyDownEvent, Keystroke, Modifiers, MouseButton, TestAppContext, VisualTestContext,
};
use sheprd_commands::Command;
use std::sync::Arc;

/// Shows `rows` from column 0 and nothing else.
fn show(view: &Entity<Smoke>, cx: &mut VisualTestContext, rows: &[&str]) {
    view.update(cx, |this, cx| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        let width = usize::from(surface.frame.width);
        for cell in &mut surface.frame.cells {
            (cell.symbol, cell.skip, cell.hyperlink) = (" ".into(), false, None);
        }
        for (row, text) in rows.iter().enumerate() {
            let mut column = row * width;
            for c in text.chars() {
                surface.frame.cells[column].symbol = c.to_string();
                column += 1;
                if unicode_width::UnicodeWidthChar::width(c) == Some(2) {
                    surface.frame.cells[column].symbol = String::new();
                    column += 1;
                }
            }
        }
        surface.frame.cursor = None;
        let surface = Some(Arc::new(surface));
        this.terminal.live.surface = surface.clone();
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = surface,
            Err(_) => panic!("inbox"),
        }
        cx.notify();
    });
    ready(view, cx);
}

fn focus(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.update(|window, cx| view.update(cx, |this, cx| this.terminal_focus.focus(window, cx)));
}

fn start(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let started = view.update(cx, |this, _| this.run_action(Command::CopyMode));
    assert!(started.is_ok(), "{started:?}");
    assert!(on(view, cx), "copy mode did not begin");
}

fn on(view: &Entity<Smoke>, cx: &VisualTestContext) -> bool {
    view.read_with(cx, |this, _| this.handoff.copy_mode.is_some())
}

/// The row and the column the cursor is drawn at.
fn cursor(view: &Entity<Smoke>, cx: &VisualTestContext) -> Option<(u16, u16)> {
    view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref()?;
        let drawn = this.handoff.copy_mode.as_ref()?.cursor(surface)?;
        Some((drawn.row, drawn.columns.start))
    })
}

fn opened<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    rows: &[&str],
) -> (Entity<Smoke>, &'a mut VisualTestContext, Wire) {
    let (view, cx, wire) = connected(cx, name);
    show(&view, cx, rows);
    focus(&view, cx);
    start(&view, cx);
    (view, cx, wire)
}

#[gpui::test]
fn issue_1287_keys_select_and_copy_whole_characters(cx: &mut TestAppContext) {
    let (view, cx, wire) = opened(cx, "copy-mode", &["a日本😀b"]);
    assert_eq!(cursor(&view, cx), Some((0, 0)));
    cx.simulate_keystrokes("v");
    for column in [1, 3, 5] {
        cx.simulate_keystrokes("l");
        assert_eq!(cursor(&view, cx), Some((0, column)));
    }
    cx.simulate_keystrokes("y");
    assert_eq!(clipboard(cx).as_deref(), Some("a日本😀"));
    assert!(!on(&view, cx), "Copy did not end copy mode");
    assert_eq!(received(&view, cx, &wire), [], "the terminal got input");
    // Typing goes on where it was.
    view.read_with(cx, |this, _| assert!(!this.handoff.blocks_input()));
    ready(&view, cx);
    cx.simulate_input("x");
    assert_ne!(received(&view, cx, &wire), []);
}

#[gpui::test]
fn issue_1287_lines_and_blocks(cx: &mut TestAppContext) {
    let rows = ["one two", "日本 four", "", "end"];
    for (keys, text) in [
        ("shift-v k y", "\nend"),
        ("k k shift-v k y", "one two\n日本 four"),
        ("k k k ctrl-v j l l y", "one t\n日本"),
        ("k k k w v o y", "t"),
        ("k k k w v 0 o y", "one t"),
        ("k k k w v e y", "two"),
        // Escape drops the mark only, and v on again starts anew.
        ("v k escape v y", " "),
    ] {
        let (view, cx, wire) = opened(cx, "copy-mode-lines", &rows);
        assert_eq!(cursor(&view, cx), Some((3, 0)), "the last row with text");
        cx.simulate_keystrokes(keys);
        assert_eq!(clipboard(cx).as_deref(), Some(text), "{keys}");
        assert!(!on(&view, cx), "{keys}");
        assert_eq!(received(&view, cx, &wire), [], "{keys}");
    }
}

/// Every way out, and what does not go to the terminal meanwhile.
#[gpui::test]
fn issue_1287_keys_stay_away_from_the_terminal_until_it_ends(cx: &mut TestAppContext) {
    let (view, cx, wire) = opened(cx, "copy-mode-out", &["one two"]);
    // Copy without a mark, letters without a meaning, and text that comes
    // without a key do nothing to the terminal.
    cx.simulate_keystrokes("y z ctrl-z alt-x tab");
    cx.simulate_input("wq");
    assert!(!on(&view, cx), "q typed as text did not end it");
    assert_eq!(received(&view, cx, &wire), []);
    for out in ["escape", "q", "ctrl-c"] {
        start(&view, cx);
        cx.simulate_keystrokes(out);
        assert!(!on(&view, cx), "{out}");
    }
    start(&view, cx);
    cx.simulate_keystrokes("v l escape");
    assert!(on(&view, cx), "the first Escape drops the mark");
    view.read_with(cx, |this, _| assert!(this.handoff.selection.is_none()));
    assert_eq!(received(&view, cx, &wire), []);
    // A press on the terminal and Cancel of the bar end it too.
    cx.update(|window, cx| view.update(cx, |this, cx| this.cancel_selection(window, cx)));
    assert!(!on(&view, cx));
    assert_eq!(clipboard(cx), None);
    // Text that changes under the mark takes the mark away.
    start(&view, cx);
    cx.simulate_keystrokes("v l");
    show(&view, cx, &["xne two"]);
    view.read_with(cx, |this, _| assert!(this.handoff.selection.is_none()));
    assert!(on(&view, cx));
    show(&view, cx, &["xne two", "more"]);
    cx.simulate_keystrokes("v l");
    show(&view, cx, &["xne two", "less"]);
    view.read_with(cx, |this, _| assert!(this.handoff.selection.is_some()));
}

/// Herdr's own key starts it, where Herdr's keys are on.
#[gpui::test]
fn issue_1287_herdrs_key_starts_it(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, "copy-mode-key");
    show(&view, cx, &["one"]);
    focus(&view, cx);
    view.update(cx, |this, _| this.actions.herdr_prefix = true);
    cx.simulate_keystrokes("ctrl-b [");
    assert!(on(&view, cx));
    assert_eq!(received(&view, cx, &wire), []);
}

fn until(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    what: &str,
    done: impl Fn(&Smoke) -> bool,
) {
    let limit = Instant::now() + Duration::from_secs(15);
    while !view.read_with(cx, |this, _| done(this)) {
        assert!(Instant::now() < limit, "{what}");
        cx.executor().advance_clock(TICK);
        settle(view, cx);
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// Keys typed ahead of the scroll wait for it: `gg v j j $ y`, then the whole
/// history, whose rows were never drawn, and back to where the pane was.
#[gpui::test]
fn issue_1287_the_history_is_in_reach(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, wire, cx) = printed(cx, &host, 200);
    while wire.try_recv().is_ok() {}
    let marker = |line| Store::marker("t1", line);
    start(&view, cx);
    cx.simulate_keystrokes("g g v j j $ y");
    until(&view, cx, "the first lines", |this| {
        this.handoff.clipboard_writes == 1
    });
    let first = clipboard(cx).unwrap_or_default();
    let lines: Vec<_> = first.lines().map(str::trim_end).collect();
    assert_eq!(lines, [marker(0), marker(1), marker(2)]);
    let last = marker(199);
    until(&view, cx, "back to the bottom", |this| {
        shown(this).contains(&last)
    });
    assert!(!on(&view, cx));

    start(&view, cx);
    cx.simulate_keystrokes("k g l v shift-g k $ y");
    until(&view, cx, "the whole history", |this| {
        this.handoff.clipboard_writes == 2
    });
    let all = clipboard(cx).unwrap_or_default();
    let lines: Vec<_> = all.lines().collect();
    assert_eq!(lines.first().copied(), Some(&marker(0)[1..]));
    assert!(lines.len() > 150, "{}", lines.len());
    assert!(
        lines
            .iter()
            .skip(1)
            .zip(1..)
            .all(|(line, n)| *line == marker(n))
    );
    // A block over rows that were never drawn stays marked, and says why.
    start(&view, cx);
    cx.simulate_keystrokes("k ctrl-v g y");
    until(&view, cx, "the refusal", |this| {
        this.terminal.live.status.contains("whole block")
    });
    assert!(on(&view, cx));
    cx.simulate_keystrokes("q");
    assert!(wire.try_iter().next().is_none(), "the terminal got input");
}

/// A link that stalls, or a pane that does not scroll, holds nobody in it.
#[gpui::test]
fn issue_1287_it_ends_while_the_pane_does_not_scroll(cx: &mut TestAppContext) {
    for (keys, marked) in [
        ("q", false),
        ("ctrl-c", false),
        ("escape escape", false),
        ("escape", true),
    ] {
        let (view, cx, _wire) = opened(cx, "copy-mode-stalled", &["one", "two"]);
        // The peer has a history and never scrolls to it.
        view.update(cx, |this, _| scrollable(this, 100));
        cx.simulate_keystrokes("v g l l");
        view.read_with(cx, |this, _| {
            let mode = this.handoff.copy_mode.as_ref();
            assert!(mode.is_some_and(|mode| !mode.waiting.is_empty()), "fixture");
        });
        cx.simulate_keystrokes(keys);
        assert_eq!(on(&view, cx), marked, "{keys}");
        if marked {
            let mode_waits = view.read_with(cx, |this, _| {
                this.handoff
                    .copy_mode
                    .as_ref()
                    .map(|mode| mode.waiting.len())
            });
            assert_eq!(mode_waits, Some(0));
            assert!(cursor(&view, cx).is_some(), "the cursor is out of sight");
        }
    }
}

fn scrollable(this: &mut Smoke, history: u64) {
    let shown = this.terminal.live.surface.as_ref();
    let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
    surface.panes[0].scroll = Some(sheprd_client::protocol::PaneSurfaceScrollMetrics {
        offset_from_bottom: 0,
        max_offset_from_bottom: history,
        viewport_rows: u64::from(surface.panes[0].inner_rect.height),
    });
    let surface = Some(Arc::new(surface));
    this.terminal.live.surface = surface.clone();
    match this.terminal.link.inbox.lock() {
        Ok(mut live) => live.surface = surface,
        Err(_) => panic!("inbox"),
    }
    this.sync_handoff();
}

#[gpui::test]
fn issue_1287_a_held_key_goes_on_and_a_held_mark_does_not(cx: &mut TestAppContext) {
    let (view, cx, _wire) = opened(cx, "copy-mode-held", &["one two three"]);
    let mut hold = |key: &'static str, times: usize| {
        for turn in 0..times {
            cx.simulate_event(KeyDownEvent {
                keystroke: Keystroke::parse(key).unwrap_or_else(|e| panic!("{e}")),
                is_held: turn > 0,
                prefer_character_input: false,
            });
        }
    };
    hold("l", 4);
    hold("v", 2);
    hold("right", 3);
    assert_eq!(cursor(&view, cx), Some((0, 7)));
    view.read_with(cx, |this, _| assert!(this.handoff.selection.is_some()));
}

/// Neither a message on its way nor a tap is lost to it.
#[gpui::test]
fn issue_1287_messages_and_taps(cx: &mut TestAppContext) {
    let (view, cx, _wire) = connected(cx, "copy-mode-message");
    show(&view, cx, &["one"]);
    focus(&view, cx);
    view.update(cx, |this, _| {
        (this.handoff.message, this.handoff.preparing) = (true, true);
    });
    start(&view, cx);
    view.update(cx, |this, _| {
        assert!(this.handoff.preparing, "the message ended");
        (this.handoff.message, this.handoff.preparing) = (false, false);
    });
    for drag_select in [true, false] {
        view.update(cx, |this, _| this.handoff.drag_select = drag_select);
        ready(&view, cx);
        start(&view, cx);
        let at = crate::handoff_view::touch_selection_fixture::cell(&view, cx, 4, 4);
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        assert!(!on(&view, cx), "drag_select {drag_select}");
    }
}

/// A host's frames are its own: sizes and counts that make no sense end it.
#[gpui::test]
fn issue_1287_senseless_frames_end_it(cx: &mut TestAppContext) {
    type Edit = fn(&mut PaneSurfacePane);
    let edits: [Edit; 5] = [
        |pane| pane.inner_rect.height = 0,
        |pane| pane.inner_rect.width = 0,
        |pane| pane.inner_rect.width = u16::MAX,
        |pane| (pane.inner_rect.x, pane.inner_rect.y) = (u16::MAX, u16::MAX),
        |pane| {
            if let Some(scroll) = &mut pane.scroll {
                scroll.max_offset_from_bottom = u64::MAX;
            }
        },
    ];
    for (case, edit) in edits.into_iter().enumerate() {
        for before in [true, false] {
            let (view, cx, _wire) = opened(cx, "copy-mode-senseless", &["one"]);
            view.update(cx, |this, _| scrollable(this, 100));
            cx.simulate_keystrokes("v");
            if !before {
                cx.simulate_keystrokes("q");
            }
            view.update(cx, |this, cx| {
                let shown = this.terminal.live.surface.as_ref();
                let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
                edit(&mut surface.panes[0]);
                let surface = Some(Arc::new(surface));
                this.terminal.live.surface = surface.clone();
                match this.terminal.link.inbox.lock() {
                    Ok(mut live) => live.surface = surface,
                    Err(_) => panic!("inbox"),
                }
                this.start_copy_mode();
                for key in [Key::Down, Key::Mark(Mark::Block), Key::Bottom, Key::Right] {
                    this.copy_mode_step(key, cx);
                }
                assert!(this.handoff.copy_mode.is_none(), "{case} {before}");
            });
        }
    }
}

/// A copy that the host is not even asked for loses neither the mark nor the
/// mode.
#[gpui::test]
fn issue_1287_a_refused_copy_keeps_what_is_marked(cx: &mut TestAppContext) {
    let (view, cx, _wire) = opened(cx, "copy-mode-refused", &["one", "two"]);
    cx.simulate_keystrokes("q");
    view.update(cx, |this, _| scrollable(this, 100));
    start(&view, cx);
    cx.simulate_keystrokes("v g");
    // The pane arrives at its top; what lies between was never drawn.
    view.update(cx, |this, _| {
        let shown = this.terminal.live.surface.as_ref();
        let mut surface = (**shown.unwrap_or_else(|| panic!("surface"))).clone();
        if let Some(scroll) = &mut surface.panes[0].scroll {
            scroll.offset_from_bottom = 100;
        }
        let surface = Some(Arc::new(surface));
        this.terminal.live.surface = surface.clone();
        match this.terminal.link.inbox.lock() {
            Ok(mut live) => live.surface = surface,
            Err(_) => panic!("inbox"),
        }
        this.terminal.live.methods = Default::default();
    });
    cx.simulate_keystrokes("y");
    view.read_with(cx, |this, _| {
        assert!(
            this.terminal.live.status.contains("Copy refused"),
            "{}",
            this.terminal.live.status
        );
        assert!(this.handoff.selection.is_some(), "the mark is gone");
    });
    assert!(on(&view, cx), "copy mode ended");
    assert_eq!(clipboard(cx), None);
}
