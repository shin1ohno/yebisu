//! Issue 562: minutes of Korean typing over a busy terminal. This proves that
//! yebisu never gives the text input up; whether UIKit keeps the text view
//! first responder is a device check.
use super::*;
use crate::live::Live;

/// Applies `events` as the reader does, to the shown state and its mailbox.
fn apply(this: &mut Smoke, events: &[ClientEvent]) {
    // The reader may hold it for a moment.
    let Ok(mut inbox) = this.terminal.link.inbox.lock() else {
        panic!("inbox poisoned")
    };
    for live in [&mut this.terminal.live, &mut *inbox] {
        for event in events {
            live.apply(match event {
                ClientEvent::Snapshot(snapshot) => ClientEvent::Snapshot(snapshot.clone()),
                ClientEvent::Surface(surface) => ClientEvent::Surface(surface.clone()),
                other => panic!("unexpected {other:?}"),
            });
        }
    }
}

/// New output, and on `metadata` a new snapshot (a title or status changed)
/// ahead of the surface that belongs to it.
fn update(live: &Live, number: u64, metadata: bool) -> Vec<ClientEvent> {
    let (Some(snapshot), Some(surface)) = (&live.snapshot, &live.surface) else {
        panic!("no frame")
    };
    let mut surface = surface.as_ref().clone();
    surface.surface_revision += 1;
    if let Some(cell) = surface.frame.cells.last_mut() {
        cell.symbol = (number % 10).to_string();
    }
    let mut events = Vec::new();
    if metadata {
        let mut snapshot = snapshot.as_ref().clone();
        snapshot.revision += 1;
        surface.projection_revision = snapshot.revision;
        events.push(ClientEvent::Snapshot(Arc::new(snapshot)));
    }
    events.push(ClientEvent::Surface(Arc::new(surface)));
    events
}

#[gpui::test]
fn issue_562_korean_keeps_composing_over_minutes_of_output(cx: &mut TestAppContext) {
    let (view, cx, probe) = herdr1(cx);
    for number in 1..=300_u64 {
        view.update(cx, |this, _| {
            this.terminal.size = None;
            let events = update(&this.terminal.live, number, number % 10 == 0);
            // The snapshot and its surface can arrive in separate reads.
            for event in &events {
                apply(this, std::slice::from_ref(event));
                this.refresh_terminal_input();
            }
        });
        let gate = drawn(&view, cx);
        assert!(
            matches!(gate, Some(Gate::Accepts | Gate::Holds)),
            "update {number} gave the text input up: {gate:?}"
        );
        // Each composition stays open across output and a new snapshot.
        view.update_in(cx, |this, window, cx| {
            crate::discard_recovery_tests::prepare_ready(this, window, cx);
            match number % 20 {
                9 => this.replace_and_mark_text_in_range(None, "ㅎ", None, window, cx),
                10 => this.replace_and_mark_text_in_range(None, "한", None, window, cx),
                11 => {
                    assert_eq!(this.terminal.input.composition.text, "한", "at {number}");
                    this.replace_text_in_range(None, "한", window, cx);
                }
                _ => {}
            }
            assert!(
                !this.terminal.input.requires_gesture(),
                "update {number} fenced the text input"
            );
        });
    }
    commit(&view, cx, "end");
    let mut expected = vec!["한"; 15];
    expected.push("end");
    assert_eq!(sent_until(&probe.wire, cx, "end"), expected);
}
