//! Who is asked first for a key that several want: the host's bindings,
//! then yebisu's own chords (Copy of a selection), then a mod, and the
//! program in the terminal last.
use super::{input, panels::named, *};
use crate::mod_view::ModKey;
use gpui::ClipboardItem;
use sheprd_client::protocol::{ClientKeyCode, ClientKeyKind, ClientPaneInputEvent};

/// A terminal with a mod whose own key is `chord`.
fn with_mod_key<'a>(
    cx: &'a mut TestAppContext,
    chord: &str,
) -> (
    Entity<Smoke>,
    Receiver<ClientMessage>,
    &'a mut VisualTestContext,
) {
    let (view, receipts, cx) = recorded_terminal(cx);
    cx.update(|window, _| window.activate_window());
    view.update(cx, |this, _| {
        this.install_mod_scene(named("chat", Fixture::Counter));
        this.shell.mod_view.keys = vec![ModKey {
            action: "open".into(),
            chord: chord.into(),
        }];
    });
    redraw(&view, cx);
    cx.update(|window, cx| view.read(cx).terminal_focus.clone().focus(window, cx));
    cx.run_until_parked();
    input::ready(&view, cx);
    view.update(cx, |this, _| this.shell.mod_view.events.drain());
    (view, receipts, cx)
}

/// How often the mod was told to run its action.
fn runs(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    let events = view.update(cx, |this, _| this.shell.mod_view.events.drain());
    let runs = events.iter().filter(|e| e.kind == EventKind::Command);
    runs.count()
}

/// The keys the program got, and the first request to the host.
fn arrived(receipts: &Receiver<ClientMessage>) -> (Vec<ClientKeyCode>, Option<String>) {
    let mut keys = Vec::new();
    while let Ok(message) = receipts.recv_timeout(Duration::from_millis(500)) {
        match message {
            ClientMessage::ClientShellPaneInput { events, .. } => {
                keys.extend(events.into_iter().filter_map(|event| match event {
                    ClientPaneInputEvent::Key {
                        code,
                        kind: ClientKeyKind::Press,
                        ..
                    } => Some(code),
                    _ => None,
                }));
            }
            ClientMessage::ClientShellEndpointRequest { request, .. } => {
                let request: serde_json::Value =
                    serde_json::from_str(&request).unwrap_or_else(|e| panic!("request: {e}"));
                return (keys, request["method"].as_str().map(str::to_owned));
            }
            _ => {}
        }
    }
    (keys, None)
}

/// Control-Shift-C copies what is selected even where a mod has that key.
/// With nothing selected the mod is next, and the program gets it never.
#[gpui::test]
fn issue_1502_a_selection_is_copied_before_a_mod_gets_the_key(cx: &mut TestAppContext) {
    let (view, receipts, cx) = with_mod_key(cx, "ctrl+shift+c");
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    let selected = view.update(cx, |this, cx| {
        this.select_shown(cx);
        let selection = this.handoff.selection.as_ref();
        selection.and_then(|selection| this.selection_text(selection, false))
    });
    let selected = selected.unwrap_or_else(|| panic!("nothing selected"));
    assert!(!selected.trim().is_empty(), "fixture: no text");
    cx.simulate_keystrokes("ctrl-shift-c");
    cx.run_until_parked();
    let copied = |cx: &VisualTestContext| cx.read_from_clipboard().and_then(|item| item.text());
    assert_eq!(copied(cx), Some(selected));
    assert_eq!(runs(&view, cx), 0, "the mod took the copy chord");

    view.update(cx, |this, _| this.end_selection());
    input::ready(&view, cx);
    cx.write_to_clipboard(ClipboardItem::new_string("before".into()));
    cx.simulate_keystrokes("ctrl-shift-c");
    cx.run_until_parked();
    assert_eq!(copied(cx).as_deref(), Some("before"));
    assert_eq!(runs(&view, cx), 1);
    assert_eq!(arrived(&receipts), (vec![], None));
}

/// The key a host binds to a command runs that command, not the mod's.
#[gpui::test]
fn issue_1806_a_key_the_host_binds_never_reaches_a_mod(cx: &mut TestAppContext) {
    for (keys, runs_mod, request) in [
        ("[keys]\nnew_tab = 'ctrl+shift+a'", 0, Some("tab.create")),
        ("[keys]\nnew_tab = 'ctrl+shift+t'", 1, None),
    ] {
        let (view, receipts, cx) = with_mod_key(cx, "ctrl+shift+a");
        view.update(cx, |this, _| {
            this.actions.herdr_prefix = true;
            let terminal = &this.terminal;
            this.actions.host_keys.set_test_config(terminal, keys);
        });
        cx.simulate_keystrokes("ctrl-shift-a");
        cx.run_until_parked();
        assert_eq!(runs(&view, cx), runs_mod, "{keys}");
        let (typed, asked) = arrived(&receipts);
        assert_eq!(asked.as_deref(), request, "{keys}");
        assert_eq!(typed, [], "{keys}");
    }
}
