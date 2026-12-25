//! The mod region beside the terminal: who has the keys, and who waits.
use super::*;
use gpui::MouseButton;
use sheprd_client::protocol::ClientPaneInputEvent;

/// Waits until the terminal has a destination for input. The focus is not
/// touched.
pub(super) fn ready(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.refresh_terminal_input();
        this.terminal.input.ready
    }) {
        assert!(Instant::now() < deadline, "terminal input is not ready");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
}

/// Text the peer received, up to `count` characters.
fn received(receipts: &Receiver<ClientMessage>, count: usize) -> String {
    let mut all = String::new();
    while all.chars().count() < count {
        let message = receipts
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("only {all:?} arrived: {e}"));
        if let ClientMessage::ClientShellPaneInput { events, .. } = message {
            for event in events {
                if let ClientPaneInputEvent::TextCommit(text) = event {
                    all.push_str(&text);
                }
            }
        }
    }
    all
}

fn tap(cx: &mut VisualTestContext, node: &'static str) {
    let at = cx
        .debug_bounds(node)
        .unwrap_or_else(|| panic!("{node} not painted"));
    cx.simulate_click(at.center(), Modifiers::none());
    cx.run_until_parked();
}

fn terminal_focused(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    cx.update(|window, cx| view.read(cx).terminal_focus.is_focused(window))
}

#[gpui::test]
fn issue_2121_a_tap_in_a_mod_leaves_the_keys_with_the_terminal(cx: &mut TestAppContext) {
    let (view, receipts, cx) = recorded_terminal(cx);
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.run_until_parked();
    for node in ["mod-node-1", "mod-node-3"] {
        tap(cx, node);
        assert!(terminal_focused(&view, cx), "{node} took the focus");
    }
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let clicks: Vec<_> = events.iter().map(|e| (e.target, e.kind)).collect();
    assert_eq!(clicks, [(3, EventKind::Click)]);
    ready(&view, cx);
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(received(&receipts, 1), "x");
    // A field with a key callback does take the keys.
    view.update(cx, |this, _| this.install_mod_scene(Fixture::Form.adopt()));
    redraw(&view, cx);
    tap(cx, "mod-node-2");
    assert!(!terminal_focused(&view, cx));
}

#[gpui::test]
fn issue_2121_a_press_in_a_mod_never_reaches_the_terminal_under_it(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = recorded_terminal(cx);
    view.update(cx, |this, _| {
        this.install_mod_scene(Fixture::Counter.adopt())
    });
    redraw(&view, cx);
    ready(&view, cx);
    let label = cx
        .debug_bounds("mod-node-1")
        .unwrap_or_else(|| panic!("no label"))
        .center();
    let grid = view.read_with(cx, |this, _| this.terminal.geometry.grid);
    // The terminal ends where the region starts (issue 1809).
    assert!(!grid.contains(&label), "{label:?} is over {grid:?}");
    let beside = point(grid.origin.x + px(40.), label.y);
    // A press starts a selection on the terminal, and none in the region.
    for (at, selects) in [(label, false), (beside, true)] {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        let selected = view.read_with(cx, |this, _| this.handoff.selection.is_some());
        assert_eq!(selected, selects, "{at:?}");
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
        // Touches and scrolls ask the front layers.
        let covered = cx.update(|window, cx| view.read(cx).front_layers.covers(at, window));
        assert_eq!(covered, !selects, "{at:?}");
    }
}

#[gpui::test]
fn issue_1139_command_f_reaches_the_mods_field_as_command_f(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    view.update(cx, |this, _| this.install_mod_scene(Fixture::Form.adopt()));
    redraw(&view, cx);
    tap(cx, "mod-node-2");
    view.update(cx, |this, _| this.shell.mod_view.events.drain());
    cx.simulate_keystrokes("cmd-f f ctrl-alt-shift-f");
    cx.run_until_parked();
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let keys: Vec<_> = events
        .iter()
        .map(|e| (e.target, e.kind, e.key.as_deref().unwrap_or_default()))
        .collect();
    assert_eq!(
        keys,
        ["cmd-f", "f", "ctrl-alt-shift-f"].map(|key| (2, EventKind::Key, key))
    );
    assert!(view.update(cx, |this, _| this.find.is_none()));
}

#[gpui::test]
fn issue_339_a_slow_mod_does_not_hold_the_terminal(cx: &mut TestAppContext) {
    let (view, receipts, cx) = recorded_terminal(cx);
    ready(&view, cx);
    let drawn = cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.load_mod_fixture("form".into(), cx);
            let drawn = this.shell.mod_view.scene.is_some();
            gpui::EntityInputHandler::replace_text_in_range(this, None, "a", window, cx);
            drawn
        })
    });
    assert!(!drawn, "the publication was adopted on the UI thread");
    // The text left before any background task ran.
    assert_eq!(received(&receipts, 1), "a");
    assert!(view.update(cx, |this, _| this.shell.mod_view.scene.is_none()));
    // The adoption waits for a background thread. A task of the UI thread
    // would hold the terminal just as much, only a moment later.
    assert!(
        cx.dispatcher.tick(true),
        "no background task adopts the publication"
    );
    cx.run_until_parked();
    let (region, scene) = view.update(cx, |this, _| {
        (
            this.shell.fit.mod_regions.m2,
            this.shell.mod_view.scene.is_some(),
        )
    });
    assert_eq!((region, scene), (ModSlot::Wants(M2_RANGE.default), true));
}
