//! Issue 871: Command-A takes the whole terminal, history included.
use super::*;
use crate::{
    core_mock::{Host, history::Store},
    find::core_find::tests::{printed, settle, wait},
    handoff_view::touch_selection_fixture::{PANE, connected_with, pump, ready},
};
use gpui::{Entity, Modifiers, MouseButton, TestAppContext, VisualTestContext};
use serde_json::json;
use sheprd_client::protocol::{ClientMessage, PaneSurfaceScrollMetrics};

fn clipboard(cx: &mut VisualTestContext) -> Option<String> {
    cx.update(|_, cx| cx.read_from_clipboard().and_then(|item| item.text()))
}

/// Lets the clock and the reader run until the status says `text`.
fn wait_status(view: &Entity<Smoke>, cx: &mut VisualTestContext, text: &str) {
    let until = Instant::now() + Duration::from_secs(15);
    loop {
        cx.executor().advance_clock(LOOK);
        cx.run_until_parked();
        let now = view.read_with(cx, |this, _| this.terminal.live.status.clone());
        if now == text {
            return;
        }
        assert!(Instant::now() < until, "{text}: still {now:?}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

fn lines(range: std::ops::Range<u64>) -> String {
    let lines = range.map(|line| Store::marker("t1", line));
    lines.collect::<Vec<_>>().join("\n")
}

#[gpui::test]
fn issue_871_command_a_and_command_c_take_the_whole_history(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, wire, cx) = printed(cx, &host, 200);
    while wire.try_recv().is_ok() {}
    cx.simulate_keystrokes("cmd-a");
    settle(&view, cx);
    view.read_with(cx, |this, _| {
        let selection = this.handoff.selection.as_ref();
        let selection = selection.unwrap_or_else(|| panic!("nothing selected"));
        let rect = this
            .terminal
            .live
            .surface
            .as_ref()
            .map(|s| s.panes[0].inner_rect);
        let rect = rect.unwrap_or_else(|| panic!("no pane"));
        assert_eq!(selection.anchor, (rect.x, rect.y));
        assert_eq!(
            selection.end,
            (rect.x + rect.width - 1, rect.y + rect.height - 1)
        );
    });
    cx.simulate_keystrokes("cmd-c");
    wait_status(&view, cx, "Selection copied");
    assert_eq!(clipboard(cx), Some(lines(0..200)));
    // What it prints meanwhile belongs to it too.
    host.history().print("t1", 30);
    let last = Store::marker("t1", 229);
    wait(&view, cx, "more lines", |this| {
        crate::find::core_find::tests::shown(this).contains(&last)
    });
    cx.simulate_keystrokes("cmd-c");
    wait_status(&view, cx, "Selection copied");
    assert_eq!(clipboard(cx), Some(lines(0..230)));
    assert!(wire.try_iter().next().is_none(), "the terminal got input");
    // Shift and a press choose less: what is drawn up to there.
    let press = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let surface = surface.unwrap_or_else(|| panic!("no surface"));
        let cell = this.terminal.geometry.cell_bounds(surface, (3, 2));
        cell.unwrap_or_else(|| panic!("no cell")).center()
    });
    cx.simulate_mouse_down(press, MouseButton::Left, Modifiers::shift());
    cx.simulate_mouse_up(press, MouseButton::Left, Modifiers::shift());
    cx.simulate_keystrokes("cmd-c");
    let less = clipboard(cx).unwrap_or_default();
    assert_eq!(less.lines().count(), 3, "{less}");
    // The edit menu's Select All does the same; Shift with Command-A is no
    // Select All.
    cx.simulate_keystrokes("x cmd-shift-a");
    assert!(view.read_with(cx, |this, _| this.handoff.selection.is_none()));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.edit_menu.offers_all = true;
            this.native_menu_action(crate::edit_menu::EditAction::SelectAll, None, window, cx);
            this.edit_menu.offers_all = false;
            assert!(this.unseen_selected().is_some());
        });
    });
    // Any key goes back to typing.
    cx.simulate_keystrokes("x");
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.handoff.selection.is_none()));
    // Where Command types Control, Command-A stays the program's.
    while wire.try_recv().is_ok() {}
    view.update(cx, |this, _| {
        this.terminal.input.options.command_control = true;
    });
    cx.simulate_keystrokes("cmd-a");
    settle(&view, cx);
    assert!(view.read_with(cx, |this, _| this.handoff.selection.is_none()));
    assert!(wire.try_iter().next().is_some(), "no Control-A");
}

/// More than the host replays: the newest rows, and the status says so.
#[gpui::test]
fn issue_871_a_history_longer_than_the_replay_says_what_was_copied(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 200);
    let reading = Arc::new(Reading::default());
    let ask = crate::core::read_all::Ask {
        pane: "t1".into(),
        size: Size::new(80, 24).unwrap_or_else(|e| panic!("{e}")),
        rows: 1_000_000,
        span: None,
        join_wrapped: false,
        reading: Arc::downgrade(&reading),
    };
    view.update(cx, |this, _| {
        let core = this.terminal.core.as_ref();
        let core = core.unwrap_or_else(|| panic!("no core"));
        core.send(crate::core::Command::ReadAll(ask))
            .unwrap_or_else(|e| panic!("{e}"));
    });
    let until = Instant::now() + Duration::from_secs(10);
    let outcome = loop {
        if let Some(outcome) = reading.take() {
            break outcome;
        }
        assert!(Instant::now() < until, "nothing read");
        std::thread::sleep(Duration::from_millis(5));
    };
    let Outcome::Text { text, newest } = outcome else {
        panic!("{outcome:?}")
    };
    assert_eq!(text, lines(0..200));
    assert!(newest.is_some_and(|rows| rows >= 200), "{newest:?}");
    view.update(cx, |this, cx| {
        this.handoff.reading = Some(reading.clone());
        let stamp = this.handoff.stamp.clone();
        let stamp = stamp.unwrap_or_else(|| panic!("no destination"));
        let until = Instant::now() + PATIENCE;
        assert!(
            this.poll_copy_all(&reading, &stamp, until, cx),
            "nothing is here yet"
        );
        reading.put(Outcome::Text {
            text: "tail".into(),
            newest: Some(10_000),
        });
        assert!(!this.poll_copy_all(&reading, &stamp, until, cx));
        assert_eq!(this.terminal.live.status, "Copied the newest 10000 rows");
        // Too much, too late, or another terminal: the clipboard stays.
        for (outcome, late, moved, says) in [
            (
                Some(Outcome::TooLong),
                false,
                false,
                "The selection is too long to copy",
            ),
            (None, true, false, "Not copied: the terminal was not read"),
            (
                Some(Outcome::Text {
                    text: "other".into(),
                    newest: None,
                }),
                false,
                true,
                "Not copied: the terminal was not read",
            ),
        ] {
            let reading = Arc::new(Reading::default());
            this.handoff.reading = Some(reading.clone());
            if let Some(outcome) = outcome {
                reading.put(outcome);
            }
            let mut asked = stamp.clone();
            asked.selection += u64::from(moved);
            let until = if late { Instant::now() } else { until };
            assert!(!this.poll_copy_all(&reading, &asked, until, cx));
            assert_eq!(this.terminal.live.status, says);
        }
    });
    assert_eq!(clipboard(cx).as_deref(), Some("tail"));
}

/// Herdr 1 reads its own history: one request for every row of the pane.
#[gpui::test]
fn issue_871_herdr_1_is_asked_for_every_row(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected_with(cx, "select-all", crate::mock_peer::connect_quiet_scroll);
    view.update(cx, |this, _| {
        let Some(shown) = this.terminal.live.surface.as_ref() else {
            panic!("surface")
        };
        let mut surface = (**shown).clone();
        surface.panes[0].scroll = Some(PaneSurfaceScrollMetrics {
            offset_from_bottom: 0,
            max_offset_from_bottom: 500,
            viewport_rows: u64::from(surface.frame.height),
        });
        let surface = Some(Arc::new(surface));
        this.terminal.live.surface = surface.clone();
        let Ok(mut live) = this.terminal.link.inbox.lock() else {
            panic!("inbox")
        };
        live.surface = surface;
    });
    ready(&view, cx);
    while wire.try_recv().is_ok() {}
    cx.update(|window, cx| view.update(cx, |this, cx| this.terminal_focus.focus(window, cx)));
    cx.simulate_keystrokes("cmd-a cmd-c");
    let request = std::iter::from_fn(|| wire.recv_timeout(Duration::from_secs(5)).ok())
        .find_map(|message| match message {
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: serde_json::Value = serde_json::from_str(&request).ok()?;
                (request["method"] == "pane.selection.read").then_some(request)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("no request"));
    let rows = view.read_with(cx, |this, _| {
        this.terminal
            .live
            .surface
            .as_ref()
            .map(|s| (s.frame.width, s.frame.height))
    });
    let (width, height) = rows.unwrap_or_else(|| panic!("no surface"));
    assert_eq!(
        request["params"],
        json!({"pane_id": PANE, "anchor": {"row": 0, "col": 0},
               "cursor": {"row": 500 + u32::from(height) - 1, "col": width - 1}})
    );
    let id = request["id"].as_str().unwrap_or_default().to_owned();
    view.update(cx, |this, _| {
        let Ok(mut live) = this.terminal.link.inbox.lock() else {
            panic!("inbox")
        };
        let answer = |text: &str| {
            json!({"result": {"type": "pane_selection", "pane_id": PANE, "text": text}})
        };
        receive(&mut live, "another", &answer("wrong"));
        reject(&mut live, Some("another"));
        let long = Arc::new(Reading::default());
        let kept = live.read_all.replace(("r0".into(), Arc::downgrade(&long)));
        receive(&mut live, "r0", &answer(&"x".repeat(TEXT_LIMIT + 1)));
        assert_eq!(long.take(), Some(Outcome::TooLong));
        live.read_all = kept;
        receive(&mut live, &id, &answer("first\nlast\n\n"));
    });
    pump(&view, cx, |_| true);
    wait_status(&view, cx, "Selection copied");
    assert_eq!(clipboard(cx).as_deref(), Some("first\nlast"));
    // A program with a screen of its own has no history to take.
    view.update(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let mut surface = (**surface.unwrap_or_else(|| panic!("surface"))).clone();
        assert!(Long::all(&surface, PANE).is_some());
        surface.panes[0].alternate_screen_active = true;
        assert!(Long::all(&surface, PANE).is_none());
    });
    // A refused request ends the wait too.
    let reading = Arc::new(Reading::default());
    view.update(cx, |this, _| {
        let Ok(mut live) = this.terminal.link.inbox.lock() else {
            panic!("inbox")
        };
        live.read_all = Some(("r1".into(), Arc::downgrade(&reading)));
        reject(&mut live, Some("r1"));
    });
    assert_eq!(reading.take(), Some(Outcome::Failed));
}

/// Everything `host` has, by Command-A and Command-C, and what the status said.
fn copied_all(cx: &mut TestAppContext, host: &Host, lines: u64, says: &str) -> String {
    let (view, _wire, cx) = printed(cx, host, lines);
    // The pause between the parts of the read's own paint.
    host.history().pace(Duration::from_millis(3));
    cx.simulate_keystrokes("cmd-a cmd-c");
    wait_status(&view, cx, says);
    clipboard(cx).unwrap_or_default()
}

/// A core sends the screen after it scrolled the history out. A slow link
/// brings that late, and it is not left out.
#[gpui::test]
fn issue_871_a_slow_link_loses_no_end(cx: &mut TestAppContext) {
    let host = Host::default();
    host.history().paint_as_a_core();
    let text = copied_all(cx, &host, 200, "Selection copied");
    assert_eq!(text, lines(0..200));
}

#[gpui::test]
fn issue_871_a_slow_link_and_a_history_past_the_replay(cx: &mut TestAppContext) {
    let host = Host::default();
    host.history().paint_as_a_core();
    let (view, _wire, cx) = printed(cx, &host, 200);
    host.history().print("t1", 11_800);
    let last = Store::marker("t1", 11_999);
    wait(&view, cx, "the last line", |this| {
        crate::find::core_find::tests::shown(this).contains(&last)
    });
    host.history().pace(Duration::from_millis(1));
    cx.simulate_keystrokes("cmd-a cmd-c");
    let until = Instant::now() + Duration::from_secs(30);
    while view.read_with(cx, |this, _| this.handoff.clipboard_writes) == 0 {
        assert!(Instant::now() < until, "nothing copied");
        cx.executor().advance_clock(LOOK);
        cx.run_until_parked();
        std::thread::sleep(Duration::from_millis(5));
    }
    let status = view.read_with(cx, |this, _| this.terminal.live.status.clone());
    let text = clipboard(cx).unwrap_or_default();
    let rows = text.lines().count() as u64;
    assert_eq!(text, lines(12_000 - rows..12_000));
    assert!((10_000..12_000).contains(&rows), "{rows}");
    assert_eq!(status, format!("Copied the newest {rows} rows"));
}

/// The text of an older Copy does not come after a newer one.
#[gpui::test]
fn issue_871_a_newer_copy_ends_the_wait_for_everything(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 200);
    cx.simulate_keystrokes("cmd-a cmd-c");
    let old = view.read_with(cx, |this, _| this.handoff.reading.clone());
    let old = old.unwrap_or_else(|| panic!("nothing is read"));
    view.update(cx, |this, cx| {
        this.select_shown(cx);
        this.copy_selection(cx);
    });
    let word = clipboard(cx);
    old.put(Outcome::Text {
        text: "older".into(),
        newest: None,
    });
    for _ in 0..5 {
        cx.executor().advance_clock(LOOK);
        cx.run_until_parked();
    }
    assert_eq!(clipboard(cx), word);
}

/// A message on its way, and the keys behind it, are not lost.
#[gpui::test]
fn issue_871_select_all_ends_no_message(cx: &mut TestAppContext) {
    let host = Host::default();
    let (view, _wire, cx) = printed(cx, &host, 200);
    view.update(cx, |this, _| {
        (this.handoff.message, this.handoff.preparing) = (true, true);
    });
    cx.simulate_keystrokes("cmd-a");
    view.read_with(cx, |this, _| assert!(this.handoff.preparing));
}

/// Rows are asked of Herdr 1 by number: an answer that begins or ends
/// otherwise than what is marked is about other rows.
#[test]
fn issue_1287_herdr_1_answers_for_the_marked_rows_only() {
    let asked = |text: &str| {
        let reading = Arc::new(Reading {
            ends: Some(("ne".into(), "  日本 e".into())),
            ..Reading::default()
        });
        let mut live = Live::default();
        live.read_all = Some(("r".into(), Arc::downgrade(&reading)));
        let answer = json!({"result": {"type": "pane_selection", "pane_id": PANE, "text": text}});
        receive(&mut live, "r", &answer);
        reading.take()
    };
    let text = "ne\ntwo  \n  日本 e\n";
    let whole = Outcome::Text {
        text: text.trim_end().into(),
        newest: None,
    };
    assert_eq!(asked(text), Some(whole));
    assert_eq!(asked("two\n  日本 e"), Some(Outcome::Failed));
    assert_eq!(asked("ne\ntwo"), Some(Outcome::Failed));
}

/// A terminal that is opened again has its own rows and none of the attach's:
/// an empty one above the history and one before the screen.
#[gpui::test]
fn issue_871_the_drawn_terminal_has_no_rows_of_the_attach(cx: &mut TestAppContext) {
    let host = Host::default();
    host.history().paint_as_a_core();
    let (view, _wire, cx) = printed(cx, &host, 200);
    let rows = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        let pane = surface.map(|surface| surface.panes[0].clone());
        let pane = pane.unwrap_or_else(|| panic!("no pane"));
        let history = pane
            .scroll
            .map_or(0, |scroll| scroll.max_offset_from_bottom);
        history + u64::from(pane.inner_rect.height)
    });
    assert_eq!(rows, 200);
}
