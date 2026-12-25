//! Settings › Input › Page Up and Page Down: Scroll history, on Herdr 1.
//! Herdr 2, with a real emulator, is in `herdr2.rs`.
use super::*;
use sheprd_client::protocol::ClientKeyCode;

/// The lines scrolled, and the keys the program got, for one press.
fn press(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Wire,
    key: &'static str,
) -> (Vec<(String, ClientMouseKind, u16)>, Vec<ClientKeyCode>) {
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.terminal_focus.focus(window, cx);
            this.terminal.size = None;
            this.refresh_terminal_input();
            this.terminal.input.fresh_gesture();
            let keystroke = gpui::Keystroke::parse(key).unwrap_or_else(|e| panic!("{e}"));
            let event = gpui::KeyDownEvent {
                keystroke,
                is_held: false,
                prefer_character_input: false,
            };
            this.terminal_key_down(&event, window, cx);
        })
    });
    let (mut wheels, mut keys) = (Vec::new(), Vec::new());
    for message in messages(view, cx, wire) {
        let ClientMessage::ClientShellPaneInput { pane_id, events } = message else {
            continue;
        };
        for event in events {
            match event {
                ClientPaneInputEvent::Mouse { kind, lines, .. } => {
                    wheels.push((pane_id.clone(), kind, lines))
                }
                ClientPaneInputEvent::Key { code, .. } => keys.push(code),
                other => panic!("{other:?}"),
            }
        }
    }
    (wheels, keys)
}

/// herdr-app #160: the page keys move the focused pane's history by what it
/// shows, and stay the program's with a modifier, when it reads the mouse, is
/// on the alternate screen or has no history, and without the setting.
#[gpui::test]
fn issue_160_page_keys_scroll_the_history_or_reach_the_program(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx);
    let turn = |on: bool, cx: &mut VisualTestContext| {
        view.update(cx, |this, _| this.feel.page_keys_scroll = on);
    };
    install(&view, cx, scrolled(0, |_| {}));
    let program = |key| (vec![], vec![key]);
    let up_key = || program(ClientKeyCode::PageUp);
    assert_eq!(press(&view, cx, &wire, "pageup"), up_key(), "the default");
    turn(true, cx);
    // The second comes before any answer to the first.
    for _ in 0..2 {
        assert_eq!(
            press(&view, cx, &wire, "pageup"),
            (vec![up(FOCUSED, 24)], vec![])
        );
    }
    assert_eq!(
        press(&view, cx, &wire, "pagedown"),
        (
            vec![(FOCUSED.into(), ClientMouseKind::ScrollDown, 24)],
            vec![]
        )
    );
    assert_eq!(press(&view, cx, &wire, "shift-pageup"), up_key());
    assert_eq!(
        press(&view, cx, &wire, "home"),
        program(ClientKeyCode::Home)
    );
    type Edit = fn(&mut PaneSurfacePane);
    let programs: [(&str, Edit); 3] = [
        ("mouse", |p| p.mouse_reporting = true),
        ("alternate screen", |p| p.alternate_screen_active = true),
        ("no history", |p| {
            p.scroll = Some(PaneSurfaceScrollMetrics {
                offset_from_bottom: 0,
                max_offset_from_bottom: 0,
                viewport_rows: 24,
            })
        }),
    ];
    for (name, edit) in programs {
        install(&view, cx, scrolled(0, edit));
        assert_eq!(press(&view, cx, &wire, "pageup"), up_key(), "{name}");
    }
}
