use super::*;
use crate::shell::shared_doc_rig::{Shared, block, redraw, tab};
use gpui::{Modifiers, TestAppContext, TouchEvent, TouchId, VisualTestContext};
use serde_json::{Value, json};

/// `[ t1 | t2 | t3 ]`, drawn as a split.
fn three<'a>(cx: &'a mut TestAppContext, host: &str) -> (Shared, &'a mut VisualTestContext) {
    let row = tab("tb1", "row", vec![block("t1"), block("t2"), block("t3")]);
    let doc = json!({"spaces": [{"id": "sp1", "tabs": [row]}]});
    let (shared, cx) = Shared::open(cx, host, doc, &["t1", "t2", "t3"]);
    cx.simulate_resize(size(px(2400.), px(1200.)));
    shared.until(cx, "three panes", |this| this.gripped_frames().len() == 3);
    (shared, cx)
}

fn frame(shared: &Shared, cx: &mut VisualTestContext, pane: &str) -> Bounds<Pixels> {
    let frames = shared.view.read_with(cx, |this, _| this.gripped_frames());
    let found = frames.into_iter().find(|(id, _)| id == pane);
    found.unwrap_or_else(|| panic!("{pane} is not drawn")).1
}

/// The held pane as the painter drew it, and whether it marks a landing.
fn drawn(shared: &Shared, cx: &mut VisualTestContext) -> (Option<String>, bool) {
    redraw(cx);
    shared.view.read_with(cx, |this, _| {
        let frames = &this.terminal.painter.frames;
        (frames.held.clone(), frames.landing.is_some())
    })
}

fn tree(shared: &Shared) -> Value {
    shared.doc()["spaces"][0]["tabs"][0]["root"].clone()
}

#[gpui::test]
fn issue_2059_a_pane_held_by_its_grip_is_marked_until_it_is_let_go(cx: &mut TestAppContext) {
    let (shared, cx) = three(cx, "grip-reset");
    let before = (
        tree(&shared),
        shared.view.read_with(cx, |this, _| this.core_tabs()),
    );
    let outline = frame(&shared, cx, "t2");
    let grip = point(outline.center().x, outline.top());
    let away = grip + point(px(0.), px(-40.));
    for ending in ["outside", "escape", "itself", "cancelled", "tap"] {
        cx.simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
        assert_eq!(drawn(&shared, cx), (None, false), "a press alone, {ending}");
        if ending != "tap" {
            cx.simulate_mouse_move(away, MouseButton::Left, Modifiers::none());
            assert_eq!(drawn(&shared, cx), (Some("t2".into()), false), "{ending}");
        }
        match ending {
            "escape" => {
                cx.simulate_keystrokes("escape");
                assert_eq!(drawn(&shared, cx), (None, false), "{ending}");
                // The release over another pane then moves nothing.
                let other = frame(&shared, cx, "t3").center();
                cx.simulate_mouse_move(other, MouseButton::Left, Modifiers::none());
                cx.simulate_mouse_up(other, MouseButton::Left, Modifiers::none());
            }
            "itself" => {
                cx.simulate_mouse_up(outline.center(), MouseButton::Left, Modifiers::none());
            }
            "cancelled" => shared.view.update(cx, |this, _| {
                let event = TouchDragEvent {
                    start_position: grip,
                    position: away,
                    phase: TouchPhase::Cancelled,
                };
                assert!(this.grip_touch(&event, false));
            }),
            _ => cx.simulate_mouse_up(
                if ending == "tap" { grip } else { away },
                MouseButton::Left,
                Modifiers::none(),
            ),
        }
        assert_eq!(drawn(&shared, cx), (None, false), "{ending}");
        std::thread::sleep(std::time::Duration::from_millis(120));
        shared.until(cx, "a read", |_| true);
        let mut now = shared.view.read_with(cx, |this, _| this.core_tabs());
        if ending == "tap" {
            // A tap there is a tap on the pane, which takes the focus.
            assert_eq!(now[0].focused_pane, 1);
            now[0].focused_pane = before.1[0].focused_pane;
        }
        assert_eq!((tree(&shared), now), before, "{ending}");
    }
    assert!(shared.host.doc().sets().is_empty(), "no layout was sent");
    // Nothing of it reached a terminal as a selection either.
    assert!(
        shared
            .view
            .read_with(cx, |this, _| this.handoff.selection.is_none())
    );
}

#[gpui::test]
fn a_pane_dropped_on_another_goes_to_the_side_shown(cx: &mut TestAppContext) {
    let (shared, cx) = three(cx, "grip-drop");
    let from = frame(&shared, cx, "t1");
    let to = frame(&shared, cx, "t3");
    let grip = point(from.center().x, from.top());
    let below = point(to.center().x, to.bottom() - px(20.));
    cx.simulate_mouse_down(grip, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(below, MouseButton::Left, Modifiers::none());
    assert_eq!(drawn(&shared, cx), (Some("t1".into()), true));
    let landing = shared.view.read_with(cx, |this, _| this.grip_landing());
    let landing = landing.unwrap_or_else(|| panic!("no landing"));
    assert_eq!((landing.beside.as_str(), landing.side), ("t3", Side::Down));
    assert_eq!(landing.half.bottom(), to.bottom());
    cx.simulate_mouse_up(below, MouseButton::Left, Modifiers::none());
    shared.until(cx, "the move", |this| {
        let tab = this.core_tabs().remove(0);
        tab.panes == ["t2", "t3", "t1"]
    });
    let root = tree(&shared);
    assert_eq!(root["children"][1]["type"], json!("column"));
    assert_eq!(drawn(&shared, cx), (None, false));
    let live = shared.host.doc().runs();
    assert!(live.is_empty(), "nothing was started again");
}

/// herdr-app #1648 in the shared layout, from the tab's own menu item.
#[gpui::test]
fn issue_1648_a_shared_tab_moves_beside_the_open_pane(cx: &mut TestAppContext) {
    let doc = json!({"spaces": [{"id": "sp1", "tabs": [
        tab("tb1", "row", vec![block("t1")]),
        tab("tb2", "column", vec![block("t2"), block("t3")]),
    ]}]});
    let (shared, cx) = Shared::open(cx, "move-shared", doc, &["t1", "t2", "t3"]);
    shared.view.update(cx, |this, _| {
        let (command, reason) = this.tab_move("tb2");
        assert_eq!(reason, None);
        this.core_command(command.unwrap_or_else(|| panic!("no move")));
    });
    shared.until(cx, "one tab", |this| {
        let tabs = this.core_tabs();
        tabs.len() == 1 && tabs[0].panes == ["t1", "t2", "t3"]
    });
    assert_eq!(tree(&shared)["children"][1]["type"], json!("column"));
}

/// The grip lies over the padding of its pane. A tap there did before what a
/// tap on the terminal does, also on the pane that has the focus already: the
/// keys come back to the terminal, and with them the keyboard. A finger is
/// offered to the grip as a drag when it lands, so no mouse event comes of it.
#[gpui::test]
fn a_tap_on_the_grip_of_the_open_pane_gives_the_terminal_the_keys(cx: &mut TestAppContext) {
    let (shared, cx) = three(cx, "grip-keys");
    let outline = frame(&shared, cx, "t1");
    let focused = |cx: &mut VisualTestContext| {
        cx.update(|window, cx| shared.view.read(cx).terminal_focus.is_focused(window))
    };
    for (down, finger) in [(0., false), (8., false), (0., true), (8., true)] {
        cx.update(|window, cx| window.blur(cx));
        redraw(cx);
        assert!(!focused(cx), "fixture");
        let at = point(outline.center().x, outline.top() + px(down));
        let touch = |cx: &mut VisualTestContext, phase| {
            cx.simulate_event(TouchEvent {
                id: TouchId(3),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
        };
        if finger {
            touch(cx, TouchPhase::Started);
        } else {
            cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        }
        assert!(
            shared
                .view
                .read_with(cx, |this, _| this.shell.panes.grip.is_some()),
            "not the grip at {down}, finger {finger}"
        );
        if finger {
            touch(cx, TouchPhase::Ended);
        } else {
            cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        }
        redraw(cx);
        assert!(focused(cx), "the keys stayed away, {down}, finger {finger}");
        shared.view.read_with(cx, |this, _| {
            assert!(this.shell.panes.grip.is_none());
            assert!(!this.handoff.blocks_input(), "typing waits, {down}");
        });
    }
}
