//! herdr-app #1494: the momentum of a scroll that began in the terminal
//! reached the tab bar and switched tabs back and forth. A tab changes only
//! by a gesture that began on the row.
use super::*;
use gpui::{ScrollDelta, ScrollEvent, ScrollSource, TouchPhase, VisualTestContext, point};
use sheprd_client::protocol::{ClientMessage, ClientPaneInputEvent};
use std::{
    sync::{Arc, mpsc::Receiver},
    time::{Duration, Instant},
};

const END: &str = "issue-1494-end";

/// What the peer was sent before a paste sent now.
fn sent(
    view: &gpui::Entity<Smoke>,
    cx: &mut VisualTestContext,
    wire: &Receiver<ClientMessage>,
) -> Vec<ClientMessage> {
    let end = || ClientPaneInputEvent::Paste(END.into());
    view.update(cx, |this, _| {
        let Some(handle) = this.terminal.link.handle.as_ref() else {
            panic!("handle");
        };
        handle
            .send_input("boot-v1", "w1:p1", [end()])
            .unwrap_or_else(|e| panic!("sentinel: {e}"));
    });
    let mut seen = Vec::new();
    loop {
        let message = wire
            .recv_timeout(Duration::from_secs(5))
            .unwrap_or_else(|e| panic!("wire: {e}"));
        if matches!(&message, ClientMessage::ClientShellPaneInput { events, .. }
            if events.contains(&end()))
        {
            return seen;
        }
        seen.push(message);
    }
}

#[gpui::test]
fn issue_1494_terminal_momentum_over_the_tab_row_switches_no_tab(cx: &mut gpui::TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(gpui::size(px(1200.), px(1000.)));
    let (client, wire) =
        crate::mock_peer::connect_quiet().unwrap_or_else(|error| panic!("peer: {error}"));
    view.update(cx, |this, _| {
        this.select_host("tab-momentum");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some() && !this.row_tabs().is_empty()
    }) {
        assert!(Instant::now() < deadline, "no tabs");
        std::thread::sleep(Duration::from_millis(5));
    }
    // Three tabs, the middle one selected: a switch either way would show.
    view.update(cx, |this, cx| {
        let Some(snapshot) = this.terminal.live.snapshot.as_mut() else {
            panic!("snapshot");
        };
        let snapshot = Arc::make_mut(snapshot);
        let focused = snapshot.focused_tab_id.clone();
        let Some(mut first) = snapshot
            .tabs
            .iter()
            .find(|tab| Some(&tab.tab_id) == focused.as_ref())
            .cloned()
        else {
            panic!("a focused tab");
        };
        first.focused = false;
        let (mut before, mut after) = (first.clone(), first);
        before.tab_id = "before".into();
        after.tab_id = "after".into();
        let space = snapshot.focused_workspace_id.clone();
        snapshot.tabs.retain(|tab| {
            Some(&tab.workspace_id) != space.as_ref() || Some(&tab.tab_id) == focused.as_ref()
        });
        snapshot.tabs.insert(0, before);
        snapshot.tabs.push(after);
        cx.notify();
    });
    cx.run_until_parked();
    let selected = |cx: &mut VisualTestContext| {
        view.update(cx, |this, _| {
            let tabs = this.row_tabs().into_iter().map(|(_, _, focused)| focused);
            tabs.collect::<Vec<_>>()
        })
    };
    assert_eq!(selected(cx), [false, true, false]);
    let bounds = |cx: &mut VisualTestContext, name: &'static str| {
        cx.debug_bounds(name)
            .unwrap_or_else(|| panic!("{name} is not drawn"))
    };
    let scroll = |cx: &mut VisualTestContext, over: &'static str, (x, y): (f32, f32), phase| {
        let position = bounds(cx, over).center();
        cx.simulate_event(ScrollEvent {
            position,
            delta: ScrollDelta::Pixels(point(px(x), px(y))),
            modifiers: gpui::Modifiers::none(),
            touch_phase: phase,
            source: ScrollSource::Touch,
        });
        cx.run_until_parked();
    };
    let left = bounds(cx, "shell-tab-0").left();
    scroll(cx, "terminal-input", (0., -40.), TouchPhase::Started);
    sent(&view, cx, &wire);
    // The pointer is on the row now; the momentum changes its direction.
    let steps = [
        (0., -40.),
        (0., -25.),
        (0., 12.),
        (0., -8.),
        (24., 0.),
        (-30., 0.),
    ];
    for over in ["shell-tab-row", "shell-tab-0", "shell-tab-2"] {
        for step in steps {
            scroll(cx, over, step, TouchPhase::Moved);
            std::thread::sleep(Duration::from_millis(16));
            if step.0 == 0. {
                assert_eq!(bounds(cx, "shell-tab-0").left(), left, "{over} {step:?}");
            }
            assert_eq!(selected(cx), [false, true, false], "{over} {step:?}");
        }
    }
    let after = sent(&view, cx, &wire);
    assert!(after.is_empty(), "the row sent {after:?}");
    view.read_with(cx, |this, _| {
        assert!(this.terminal.navigating.is_none(), "a navigation began")
    });
}
