use super::{APP, MAX_CHARS, title, window_options};
use crate::palette::tests::support::connected;
use gpui::{EntityInputHandler, TestAppContext};
use std::sync::Arc;

/// Before the first frame the window already has a name.
#[test]
fn issue_1567_the_window_opens_with_a_name() {
    let titlebar = window_options().titlebar;
    let name = titlebar.and_then(|titlebar| titlebar.title);
    assert_eq!(name.as_deref(), Some("yebisu"));
}

/// The focused terminal takes text and the window, whose title is its
/// accessibility label, is named after it; any other owner of the keys is not.
#[gpui::test]
fn issue_1567_the_focused_terminal_is_a_named_text_input(cx: &mut TestAppContext) {
    for core in [false, true] {
        let (view, cx, _wire) = connected(cx, core);
        cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.terminal_focus.focus(window, cx);
                this.terminal.input.fresh_gesture();
                cx.notify();
            });
        });
        cx.run_until_parked();
        let (accepts, pane, host) = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                (
                    this.accepts_text_input(window, cx),
                    this.terminal.focused_pane_name(),
                    this.setup
                        .host_name(&this.terminal.reconnect.target)
                        .display()
                        .to_owned(),
                )
            })
        });
        assert!(accepts, "core={core}: the focused terminal refuses text");
        let pane = pane.unwrap_or_else(|| panic!("core={core}: no focused pane"));
        assert_eq!(cx.window_title(), Some(format!("{pane} · {host}")));

        if !core {
            assert_eq!(cx.window_title().as_deref(), Some("shell · sandbox"));
            // The daemon renames the pane: the next frame's title follows.
            view.update(cx, |this, cx| {
                let shown = this.terminal.live.snapshot.as_ref();
                let shown = shown.unwrap_or_else(|| panic!("no snapshot"));
                let mut snapshot = (**shown).clone();
                snapshot.panes[0].label = Some("build\nlog".into());
                this.terminal.live.snapshot = Some(Arc::new(snapshot));
                cx.notify();
            });
            cx.run_until_parked();
            assert_eq!(cx.window_title().as_deref(), Some("build log · sandbox"));
        }

        cx.update(|window, cx| {
            view.update(cx, |this, cx| this.begin_settings_modal(window, cx));
        });
        cx.run_until_parked();
        assert_eq!(cx.window_title().as_deref(), Some(APP), "Settings");
    }
}

#[test]
fn issue_1567_untrusted_names_stay_one_bounded_line() {
    assert_eq!(title(Some("a\u{1b}[31m\r\n b"), "mini"), "a [31m b · mini");
    assert_eq!(title(Some("\u{202e}txt.exe"), "mini"), "txt.exe · mini");
    assert_eq!(title(Some("\u{7}"), "mini"), "mini");
    assert_eq!(title(None, "mini"), "mini");
    assert_eq!(title(None, ""), APP);
    let long = title(Some(&"x".repeat(5000)), "mini");
    assert_eq!(long.chars().count(), MAX_CHARS + " · mini".chars().count());
}
