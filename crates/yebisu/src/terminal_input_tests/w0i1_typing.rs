//! Text and keys as UIKit's callbacks hand them over, checked by what the
//! peer receives. They prove yebisu's routing, not what an iPadOS keyboard
//! or IME sends (docs/device-check.md, "Typing from the issue list").
use super::*;
use crate::{
    app::Smoke,
    discard_recovery_tests as adapter,
    palette::tests::support::{Wire, connected},
};
use gpui::{Context, Entity, VisualTestContext, Window};
use std::time::{Duration, Instant};

const SHIFT: u8 = 1;
const END: &str = "typing-end";

/// Runs UIKit callbacks in one turn on a focused terminal whose surface has
/// the size it asked for.
fn act(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    callbacks: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>),
) {
    view.update_in(cx, |this, window, cx| {
        adapter::prepare(this, window, cx);
        assert!(this.terminal.input.ready, "fixture: the terminal is ready");
        callbacks(this, window, cx);
    });
}

fn mark(this: &mut Smoke, text: &str, window: &mut Window, cx: &mut Context<Smoke>) {
    this.replace_and_mark_text_in_range(None, text, None, window, cx);
    assert_eq!(this.terminal.input.composition.text, text);
}

fn commit(this: &mut Smoke, text: &str, window: &mut Window, cx: &mut Context<Smoke>) {
    this.replace_text_in_range(None, text, window, cx);
    assert_eq!(document(this, window, cx), "", "text stayed after {text:?}");
}

/// What UIKit reads back around the caret.
fn document(this: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>) -> String {
    this.text_for_range(0..64, &mut None, window, cx)
        .unwrap_or_else(|| panic!("no document"))
}

/// A key press and release GPUI gets.
fn press(this: &mut Smoke, name: &'static str, window: &mut Window, cx: &mut Context<Smoke>) {
    adapter::key(this, name, false, window, cx);
    adapter::release(this, name, window, cx);
}

/// Everything the Herdr 1 peer received, up to an end mark typed now.
fn received(view: &Entity<Smoke>, cx: &mut VisualTestContext, wire: &Wire) -> Vec<String> {
    let Wire::Legacy(wire) = wire else {
        panic!("not a Herdr 1 peer")
    };
    act(view, cx, |this, window, cx| commit(this, END, window, cx));
    let deadline = Instant::now() + Duration::from_secs(10);
    let mut got = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        let message = wire
            .recv_timeout(left)
            .unwrap_or_else(|e| panic!("{e}: only {got:?} arrived"));
        let ClientMessage::ClientShellPaneInput { events, .. } = message else {
            continue;
        };
        for event in events {
            match event {
                ClientPaneInputEvent::TextCommit(text) if text == END => return got,
                ClientPaneInputEvent::TextCommit(text) => got.push(format!("text {text}")),
                ClientPaneInputEvent::Key {
                    code, modifiers, ..
                } => got.push(format!("key {code:?} {modifiers}")),
                other => got.push(format!("{other:?}")),
            }
        }
    }
}

/// The bytes the Herdr 2 core received, until they are as long as `expected`
/// and no more come.
fn received_bytes(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    expected: &str,
) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    let mut got = String::new();
    while got.len() < expected.len() && Instant::now() < deadline {
        view.update(cx, |this, cx| this.poll_terminal(cx));
        cx.run_until_parked();
        wire.drain_text(&mut got);
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(100));
    wire.drain_text(&mut got);
    got
}

/// Japanese and Korean IMEs commit one clause and open the next at once.
#[gpui::test]
fn issue_1461_typing_on_after_a_conversion_keeps_the_converted_text(cx: &mut TestAppContext) {
    fn type_on(this: &mut Smoke, window: &mut Window, cx: &mut Context<Smoke>) {
        mark(this, "いま", window, cx);
        mark(this, "今", window, cx);
        commit(this, "今", window, cx);
        mark(this, "ど", window, cx);
        mark(this, "どういう", window, cx);
        commit(this, "どういう", window, cx);
        mark(this, "안", window, cx);
        commit(this, "안", window, cx);
        mark(this, "녕", window, cx);
        commit(this, "녕", window, cx);
    }
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, type_on);
    assert_eq!(
        received(&view, cx, &wire),
        ["text 今", "text どういう", "text 안", "text 녕"]
    );
    // The same while the terminal waits for a resize: the text is held, and
    // the next clause must not replace it.
    act(&view, cx, |this, window, cx| {
        this.terminal.size = Some(ConnectOptions {
            surface_size: ClientSurfaceSize { cols: 33, rows: 11 },
            ..Default::default()
        });
        type_on(this, window, cx);
        assert!(!this.terminal.input.flushed(), "fixture: the text is held");
    });
    act(&view, cx, |this, _, _| this.flush_terminal());
    let held = received(&view, cx, &wire);
    assert_eq!(held.concat().replace("text ", ""), "今どういう안녕");

    let (view, cx, wire) = connected(cx, true);
    act(&view, cx, type_on);
    let expected = "今どういう안녕";
    assert_eq!(received_bytes(&view, cx, &wire, expected), expected);
}

#[gpui::test]
fn issue_392_hangul_syllables_are_composed_and_sent_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, window, cx| {
        for (steps, syllable) in [(["ㅎ", "하", "한"], "한"), (["ㄱ", "그", "글"], "글")] {
            for step in steps {
                mark(this, step, window, cx);
                let marked = this.marked_text_range(window, cx);
                assert_eq!(marked, Some(0..1), "{step} is not one marked syllable");
            }
            commit(this, syllable, window, cx);
        }
    });
    assert_eq!(received(&view, cx, &wire), ["text 한", "text 글"]);
}

/// Vietnamese Telex, both ways an input method can deliver it.
#[gpui::test]
fn issue_231_telex_sends_the_accented_letter(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, window, cx| {
        mark(this, "a", window, cx);
        mark(this, "â", window, cx);
        commit(this, "â", window, cx);
    });
    assert_eq!(received(&view, cx, &wire), ["text â"]);
    act(&view, cx, |this, window, cx| {
        commit(this, "a", window, cx);
        press(this, "backspace", window, cx);
        commit(this, "â", window, cx);
    });
    assert_eq!(
        received(&view, cx, &wire),
        ["text a", "key Backspace 0", "text â"]
    );
}

/// The keys go to the input method, which marks the growing word.
#[test]
fn issue_93_telex_keys_are_left_to_the_input_method() {
    for report_all in [false, true] {
        let mut input = ready();
        input.report_all = report_all;
        for (name, word) in [
            ("t", "t"),
            ("i", "ti"),
            ("e", "tie"),
            ("e", "tiê"),
            ("s", "tiế"),
            ("n", "tiến"),
            ("g", "tiếng"),
        ] {
            assert_eq!(
                input.key_down(&key(name, false), report_all),
                None,
                "{name} went to the terminal"
            );
            input.mark(word, None);
            assert_eq!(input.composition.text, word);
            assert_eq!(input.key_up(name), None);
            assert_eq!(input.next(), None, "{word} left before the commit");
        }
        assert_eq!(
            input.commit("tiếng").map(|input| input.event),
            Some(ClientPaneInputEvent::TextCommit("tiếng".into()))
        );
    }
}

/// While Japanese text is marked, Ctrl+J, Ctrl+K and Ctrl+L convert it.
#[test]
fn issue_766_control_j_converts_marked_text_and_types_no_newline() {
    let mut input = marked();
    for name in ["ctrl-j", "ctrl-k", "ctrl-l"] {
        let event = key(name, false);
        assert_eq!(input.key_down(&event, false), None, "{name} leaked");
        assert_eq!(input.key_drop(&event, false), Some(KeyDrop::Composing));
        assert_eq!(input.composition.text, "a😀かな", "{name} changed the text");
        assert!(!input.requires_gesture(), "{name} ended the composition");
    }
    assert_eq!(
        input.commit("仮名").map(|input| input.event),
        Some(ClientPaneInputEvent::TextCommit("仮名".into()))
    );
    assert_eq!(
        input
            .key_down(&key("ctrl-j", false), false)
            .map(|input| input.event),
        Some(expected_key(
            ClientKeyCode::Char('j'),
            CONTROL,
            ClientKeyKind::Press,
            false
        ))
    );
    assert_eq!(input.key_up("j"), None, "a second Ctrl+J at release");
}

/// UIKit reads an empty document after a commit, so an IME finds no earlier
/// character to put a space against.
#[gpui::test]
fn issue_1940_a_line_break_leaves_the_ime_no_earlier_text(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, false);
    for (name, sent) in [
        ("shift-enter", format!("key Enter {SHIFT}")),
        ("enter", "key Enter 0".into()),
        ("tab", "key Tab 0".into()),
    ] {
        act(&view, cx, |this, window, cx| {
            mark(this, "測試", window, cx);
            commit(this, "測試", window, cx);
            press(this, name, window, cx);
            assert_eq!(document(this, window, cx), "", "text before the caret");
            let caret = this
                .selected_text_range(false, window, cx)
                .map(|selection| selection.range);
            assert_eq!(caret, Some(0..0), "the caret after {name}");
            commit(this, "2", window, cx);
        });
        assert_eq!(
            received(&view, cx, &wire),
            ["text 測試".to_owned(), sent, "text 2".to_owned()],
            "{name}"
        );
    }
}

/// Text replacement, dictation and snippet keyboards hand over whole strings.
#[gpui::test]
fn issue_1279_text_that_starts_with_a_space_arrives_whole(cx: &mut TestAppContext) {
    let pieces = [
        " -> ",
        "https://example.com/",
        " and sixteen more",
        "\tfoo",
        "\rbar",
    ];
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, window, cx| {
        for piece in pieces {
            commit(this, piece, window, cx);
        }
    });
    assert_eq!(
        received(&view, cx, &wire),
        pieces.map(|piece| format!("text {piece}"))
    );
    let (view, cx, wire) = connected(cx, true);
    act(&view, cx, |this, window, cx| {
        for piece in pieces {
            commit(this, piece, window, cx);
        }
    });
    let expected = pieces.concat();
    assert_eq!(received_bytes(&view, cx, &wire, &expected), expected);
}

/// Another client typed `asdfsdf`; each Backspace here still reaches the
/// program, before and after text of our own.
#[gpui::test]
fn issue_1931_backspace_deletes_what_another_client_typed(cx: &mut TestAppContext) {
    let host = crate::core_mock::Host::default();
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1200.), px(1000.)));
    let (backend, wire) = host
        .recorded(false)
        .unwrap_or_else(|e| panic!("core peer: {e}"));
    let wire = Wire::Core(wire);
    view.update(cx, |this, cx| {
        this.select_host("private-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    cx.update(|window, _| window.activate_window());
    let wait = |cx: &mut VisualTestContext, what: &str, ready: &dyn Fn(&Smoke) -> bool| {
        adapter::wait_update(&view, cx, what, |this| {
            this.refresh_terminal_input();
            ready(this)
        });
    };
    wait(cx, "connected", &|this| this.terminal.input.ready);
    let pane = view.read_with(cx, |this, _| {
        crate::board::snapshot(&this.terminal.live)
            .and_then(|snapshot| snapshot.focused_pane_id.clone())
            .unwrap_or_else(|| panic!("no pane"))
    });
    host.history().deliver_fixture(&pane, b"$ asdfsdf");
    wait(cx, "the other client's text", &|this| {
        this.terminal.input.ready
            && this.terminal.live.surface.as_ref().is_some_and(|surface| {
                let text: String = surface
                    .frame
                    .cells
                    .iter()
                    .map(|cell| cell.symbol.as_str())
                    .collect();
                text.contains("$ asdfsdf")
            })
    });
    let mut early = String::new();
    wire.drain_text(&mut early);
    assert_eq!(early, "", "fixture: this client typed nothing");
    act(&view, cx, |this, window, cx| {
        for _ in 0..3 {
            assert_eq!(document(this, window, cx), "");
            press(this, "backspace", window, cx);
        }
        commit(this, "x", window, cx);
        press(this, "backspace", window, cx);
        assert_eq!(document(this, window, cx), "");
    });
    let expected = "\u{7f}\u{7f}\u{7f}x\u{7f}";
    assert_eq!(received_bytes(&view, cx, &wire, expected), expected);
}

/// Dictation can mark text with line breaks. Drawing it as one row must not
/// reach the shaper's newline check, and what is committed keeps them.
#[gpui::test]
fn issue_1692_marked_text_with_line_breaks_is_drawn_and_sent_whole(cx: &mut TestAppContext) {
    const DICTATED: &str = "first line\nsecond\r\nthird\u{85}x\u{2028}end";
    let (view, cx, wire) = connected(cx, false);
    act(&view, cx, |this, window, cx| {
        mark(this, DICTATED, window, cx);
        cx.notify();
    });
    cx.run_until_parked();
    act(&view, cx, |this, window, cx| {
        assert_eq!(
            this.terminal.input.composition.text, DICTATED,
            "drawing lost the composition"
        );
        commit(this, DICTATED, window, cx);
    });
    assert_eq!(received(&view, cx, &wire), [format!("text {DICTATED}")]);

    cx.draw(Point::default(), size(px(900.), px(900.)), |_, _| {
        canvas(
            |_, _, _| (),
            |area, _, window, cx| {
                let mut painter = TerminalPainter::default();
                let font = font("Menlo");
                let cell = size(px(painter.cell_width(&font, window, cx)), px(20.));
                let cursor = Bounds::new(area.origin + point(px(40.), px(40.)), cell);
                painter.paint_composition(DICTATED, cursor.origin, area, &font, window);
                let bounds = |range, window: &mut Window| {
                    painter.composition_bounds(DICTATED, range, cursor, area, &font, window)
                };
                let end = DICTATED.encode_utf16().count();
                let mut left = cursor.left();
                for index in 0..end {
                    let at = bounds(index..index + 1, window);
                    assert_eq!(at.origin.y, cursor.origin.y, "{index} is on another row");
                    assert_eq!(at.size.height, cursor.size.height);
                    assert!(index == 0 || at.left() > left, "{index} has no width");
                    left = at.left();
                    if index + 1 == end {
                        // GPUI gives the text's end anywhere on its last glyph.
                        continue;
                    }
                    let hit = at.origin + point(px(0.1), px(1.));
                    assert_eq!(
                        painter.composition_index(DICTATED, hit, cursor, area, &font, window),
                        Some(index),
                        "hit test and bounds differ"
                    );
                }
                assert!(bounds(end..end, window).left() > left);
            },
        )
        .size_full()
    });
}
