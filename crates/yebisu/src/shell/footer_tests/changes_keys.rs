//! While the Changes view is open the terminal gets no key, no text and no
//! new size; closing it gives the keys back.
use super::*;
use crate::shell::{footer::keys::KeyOwner, host_menus::MenuScope};

fn sent(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &mpsc::Receiver<ClientMessage>,
) -> (usize, usize) {
    view.update(cx, |this, _| {
        this.refresh_terminal_input();
        this.flush_terminal();
    });
    // A window on its way asks for no size before it rests.
    crate::terminal_view::settle::settled(cx);
    let messages = drain(wire, Duration::from_millis(300));
    let count = |test: fn(&ClientMessage) -> bool| messages.iter().filter(|m| test(m)).count();
    (
        count(|m| matches!(m, ClientMessage::ClientShellPaneInput { .. })),
        count(|m| matches!(m, ClientMessage::ClientShellResize { .. })),
    )
}

#[gpui::test]
fn the_changes_view_sends_the_terminal_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.update(|window, cx| view.update(cx, |this, cx| this.terminal_focus.focus(window, cx)));
    cx.run_until_parked();
    drain(&wire, Duration::from_millis(100));
    // Positive controls: a letter and a new window size reach the host.
    cx.simulate_keystrokes("a");
    cx.simulate_resize(size(px(1000.), px(900.)));
    let (keys, sizes) = sent(&view, cx, &wire);
    assert!(keys > 0 && sizes > 0, "{keys} keys, {sizes} sizes");
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.shell.changes.run = Some(std::sync::Arc::new(|_, _, _| Ok(Vec::new())));
            let shown = MenuScope {
                host: "sandbox".into(),
                space: Some("w1".into()),
            };
            this.open_changes(&shown, window, cx)
                .unwrap_or_else(|error| panic!("{error}"));
        })
    });
    cx.run_until_parked();
    view.update(cx, |this, _| {
        assert_eq!(this.key_owner(), KeyOwner::Changes);
        assert!(!this.terminal_owns_text_input());
    });
    cx.simulate_keystrokes("l s enter ctrl-c");
    cx.simulate_input("ls");
    // As when the software keyboard goes away.
    cx.simulate_resize(size(px(1000.), px(1200.)));
    assert_eq!(sent(&view, cx, &wire), (0, 0));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    view.update(cx, |this, _| {
        assert_eq!(this.key_owner(), KeyOwner::Terminal)
    });
    // Under load the peer's next frame may still be on its way; until then the
    // terminal has no destination and takes no key.
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.refresh_terminal_input();
        this.terminal.input.ready
    }) {
        assert!(Instant::now() < deadline, "no terminal to type into");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.simulate_keystrokes("z");
    let (keys, sizes) = sent(&view, cx, &wire);
    assert!(
        keys > 0 && sizes > 0,
        "{keys} keys, {sizes} sizes after closing"
    );
}

/// Choosing lines of a difference and copying them types nothing (issue 62),
/// though the terminal is right behind the view.
#[gpui::test]
fn issue_62_copying_from_a_difference_sends_the_terminal_nothing(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.shell.changes.run = Some(std::sync::Arc::new(|_, command, _| {
                Ok(if command.contains("' list '") {
                    b"yebisu-changes\0ok\0/w\0R\0/w\0\x009\0?? a.txt\0E\0\0".to_vec()
                } else {
                    b"yebisu-changes\0new\0\x0011\0rm -rf /\nls\0".to_vec()
                })
            }));
            let shown = MenuScope {
                host: "sandbox".into(),
                space: Some("w1".into()),
            };
            this.open_changes(&shown, window, cx)
                .unwrap_or_else(|error| panic!("{error}"));
        })
    });
    let wait = |cx: &mut VisualTestContext, name: &'static str| {
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            view.update(cx, |this, cx| this.poll_changes(cx));
            cx.run_until_parked();
            if let Some(bounds) = cx.debug_bounds(name) {
                return bounds.center();
            }
            assert!(Instant::now() < deadline, "{name} is not drawn");
            std::thread::sleep(Duration::from_millis(5));
        }
    };
    let file = wait(cx, "changes-file-1");
    cx.simulate_click(file, gpui::Modifiers::none());
    let line = wait(cx, "changes-line-0");
    sent(&view, cx, &wire);
    let end = line + gpui::point(px(30.), px(20.));
    cx.simulate_mouse_down(line, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_move(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.simulate_mouse_up(end, gpui::MouseButton::Left, gpui::Modifiers::none());
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-c");
    cx.run_until_parked();
    let copied = cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied.as_deref(), Some("rm -rf /\nls"));
    assert_eq!(sent(&view, cx, &wire), (0, 0));
    view.update(cx, |this, _| {
        assert_eq!(this.key_owner(), KeyOwner::Changes);
        assert!(this.handoff.selection.is_none());
    });
}
