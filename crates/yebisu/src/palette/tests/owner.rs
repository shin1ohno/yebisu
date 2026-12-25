//! The palette and the terminal under it: which one it was opened over, what
//! happens when that one is gone, and a second opening.
use super::support::{connected, connected_closable, field, on, type_text};
use crate::{
    input_target::Target,
    palette::{Entry, Owner},
    terminal::InputTarget,
};
use gpui::TestAppContext;
use std::time::{Duration, Instant};

/// Offline, or while a navigation waits, the palette opens, closes and opens
/// again at once. The second one starts empty and takes the keys.
#[gpui::test]
fn it_reopens_offline_and_during_a_navigation(cx: &mut TestAppContext) {
    use crate::board::{Navigation, Target as Going};
    for core in [false, true] {
        for offline in [false, true] {
            let (view, cx, wire) = connected(cx, core);
            on(&view, cx, |this, window, cx| {
                if offline {
                    this.terminal.live.connected = false;
                    let Ok(mut inbox) = this.terminal.link.inbox.try_lock() else {
                        panic!("inbox busy")
                    };
                    inbox.connected = false;
                } else {
                    this.terminal.navigating = Some(Navigation {
                        boot: "held".into(),
                        revision: 1,
                        target: Going::Command,
                        request: "held".into(),
                    });
                }
                assert!(this.toggle_palette(window, cx).is_ok());
            });
            type_text(&view, cx, "first");
            on(&view, cx, |this, window, cx| {
                this.close_palette(window, cx);
                assert!(
                    this.toggle_palette(window, cx).is_ok(),
                    "local reopen refused core={core} offline={offline}"
                );
                assert_eq!(field(this).text(), "", "the first query came back");
            });
            cx.run_until_parked();
            cx.simulate_input("local-only");
            cx.run_until_parked();
            cx.update(|window, cx| {
                let state = view.read(cx).palette_qa(window);
                assert_eq!(state["open"], true, "{state}");
                assert_eq!(state["session"], state["painted_session"], "{state}");
                assert_eq!(state["field_focused"], true, "{state}");
                assert_eq!(state["query"], "local-only", "{state}");
            });
            assert!(!wire.observed_contains("first"));
            assert!(!wire.observed_contains("local-only"));
        }
    }
}

/// Hosted P12 at 28c850b: the peer dropped while the palette was open, and
/// every offline reopen was refused until reconnect. The palette stays and
/// says so; Escape closes it, and the overflow entry opens a new one.
#[gpui::test]
fn a_lost_peer_ends_the_palette_and_the_overflow_opens_another(cx: &mut TestAppContext) {
    use sheprd_client::ClientEvent;
    for core in [false, true] {
        let (view, cx, wire, close) = connected_closable(cx, core);
        let overflow = |this: &mut crate::app::Smoke,
                        window: &mut gpui::Window,
                        cx: &mut gpui::Context<crate::app::Smoke>| {
            assert!(
                this.toggle_palette_from(window, cx, Entry::Overflow)
                    .is_ok(),
                "core={core}: refused"
            );
        };
        on(&view, cx, overflow);
        cx.run_until_parked();
        // Each host's own report of a lost peer: the Herdr 1 reader applies
        // `Disconnected` (link.rs); the Herdr 2 peer closes its socket and
        // the stopped worker clears `connected` (core.rs). Hosted CI at
        // 0b85922: a lost peer written into the Herdr 2 inbox was replaced by
        // the still-running worker's next publication, so it never arrived.
        if let Some(close) = &close {
            close.store(true, std::sync::atomic::Ordering::Release);
        } else {
            view.update(cx, |this, _| {
                let Ok(mut inbox) = this.terminal.link.inbox.lock() else {
                    panic!("inbox poisoned")
                };
                inbox.apply(ClientEvent::Disconnected {
                    reason: "socket closed".into(),
                    ssh: None,
                });
            });
        }
        let deadline = Instant::now() + Duration::from_secs(30);
        loop {
            view.update(cx, |this, cx| this.poll_terminal(cx));
            cx.run_until_parked();
            if !view.read_with(cx, |this, _| this.terminal.live.connected) {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "core={core}: the lost peer never reached the view"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = view.read(cx).palette_qa(window);
            assert_eq!(state["open"], true, "core={core}: it closed: {state}");
            assert_eq!(state["ended"], true, "core={core}: not said: {state}");
        });
        cx.simulate_keystrokes("escape");
        on(&view, cx, overflow);
        cx.run_until_parked();
        cx.simulate_input("offline-reopen");
        cx.run_until_parked();
        cx.update(|window, cx| {
            let state = view.read(cx).palette_qa(window);
            assert_eq!(state["open"], true, "core={core}: {state}");
            assert_eq!(state["ended"], false, "core={core}: {state}");
            assert_eq!(state["entry"], "Overflow", "{state}");
            assert_eq!(state["session"], state["painted_session"], "{state}");
            assert_eq!(state["query"], "offline-reopen", "core={core}: {state}");
        });
        assert!(!wire.observed_contains("offline-reopen"));
    }
}

#[test]
fn the_owner_is_the_terminal_and_what_answers_the_switch_to_it() {
    let target = Target {
        generation: 1,
        boot: "boot-v1".into(),
        target: InputTarget::Pane("w1:p1".into()),
    };
    let owner = Owner {
        host: "sandbox".into(),
        selection: 1,
        asked: None,
        target: Some(target.clone()),
    };
    assert!(owner.holds(&owner));
    let waiting = Owner {
        asked: Some(7),
        ..owner.clone()
    };
    let elsewhere = Owner {
        target: Some(Target {
            target: InputTarget::Pane("w1:p2".into()),
            ..target.clone()
        }),
        ..owner.clone()
    };
    assert!(
        waiting.holds(&elsewhere),
        "the answer of the person's switch"
    );
    let reconnected = Owner {
        target: Some(Target {
            generation: 2,
            ..target.clone()
        }),
        ..owner.clone()
    };
    let rebooted = Owner {
        target: Some(Target {
            boot: "boot-v2".into(),
            ..target
        }),
        ..owner.clone()
    };
    let offline = Owner {
        target: None,
        ..owner.clone()
    };
    let other_host = Owner {
        host: "elsewhere".into(),
        ..owner.clone()
    };
    let other_row = Owner {
        selection: 2,
        ..owner.clone()
    };
    for now in [
        elsewhere,
        reconnected,
        rebooted,
        offline,
        other_host,
        other_row,
        waiting,
    ] {
        assert!(!owner.holds(&now), "still {now:?}");
    }
}
