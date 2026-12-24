use super::window_options;
use crate::palette::tests::support::connected;
use gpui::TestAppContext;

/// The text-entry element's label is the window's title: never empty.
#[test]
fn issue_1567_the_window_opens_with_a_name() {
    let titlebar = window_options().titlebar;
    let name = titlebar.and_then(|titlebar| titlebar.title);
    assert_eq!(name.as_deref(), Some("yebisu"));
}

/// The focused terminal takes text, and nothing puts a pane's or a host's name
/// where the app switcher would show it.
#[gpui::test]
fn issue_1567_the_focused_terminal_takes_text_and_names_no_host(cx: &mut TestAppContext) {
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
        let accepts = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                gpui::EntityInputHandler::accepts_text_input(this, window, cx)
            })
        });
        assert!(accepts, "core={core}: the focused terminal refuses text");
        assert_eq!(
            cx.window_title(),
            None,
            "core={core}: the title was changed"
        );
    }
}
