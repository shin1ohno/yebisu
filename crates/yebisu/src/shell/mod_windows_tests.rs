//! A mod's window over the terminal: moved, resized, kept and in reach.
use super::*;
use crate::{
    mock_peer,
    mod_view::{
        EventKind, Session,
        fixtures::{callback, dim, overlay_window, publication, with},
    },
};
use gpui::{
    Bounds, Entity, Modifiers, TestAppContext, TouchEvent, TouchId, VisualTestContext, point, size,
};
use std::time::{Duration, Instant};
use yebisu_mod_wire::{Argument, Component, Op};

fn terminal(cx: &mut TestAppContext) -> (Entity<Smoke>, &mut VisualTestContext) {
    let (client, _) = mock_peer::connect_quiet().unwrap_or_else(|e| panic!("peer: {e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1000.), px(700.)));
    view.update(cx, |this, _| {
        this.select_host("mod-window");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    let deadline = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_terminal(cx);
        this.terminal.live.surface.is_some()
    }) {
        assert!(Instant::now() < deadline, "no terminal");
        std::thread::sleep(Duration::from_millis(5));
    }
    cx.run_until_parked();
    (view, cx)
}

/// Publication `pub_rev`: a docked line, and the window `notes` with a button
/// when it is `open`.
fn publish(view: &Entity<Smoke>, cx: &mut VisualTestContext, pub_rev: u64, open: bool) {
    let docked = vec![with(Component::Text, Some("docked"), &[], vec![])];
    let publish = publication(pub_rev, pub_rev * 10, docked).unwrap();
    let place = |name: &str, value: f64| Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(value)],
    };
    let publish = if open {
        let root = vec![
            place("w", 400.),
            place("h", 300.),
            place("left", 550.),
            place("top", 350.),
        ];
        let button = vec![dim("w", 80.), dim("h", 44.), callback("on_click", 9)];
        let nodes = vec![
            with(Component::VFlex, None, &[1], root),
            with(Component::Button, Some("Save"), &[], button),
        ];
        overlay_window(publish, ("notes", "Notes", true), nodes).unwrap()
    } else {
        publish
    };
    let scene = Session::new().unwrap().adopt(publish);
    view.update(cx, |this, cx| {
        this.install_mod_scene(scene);
        assert_eq!(this.shell.mod_view.error, None);
        cx.notify();
    });
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, part: &'static str) -> Bounds<Pixels> {
    cx.debug_bounds(part)
        .unwrap_or_else(|| panic!("{part} is not painted"))
}

fn rect(bounds: Bounds<Pixels>) -> [f32; 4] {
    let Bounds { origin, size } = bounds;
    [origin.x, origin.y, size.width, size.height].map(f32::from)
}

fn drag(cx: &mut VisualTestContext, part: &'static str, by: (f32, f32)) {
    let from = drawn(cx, part).center();
    let to = from + point(px(by.0), px(by.1));
    cx.simulate_mouse_down(from, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
}

fn inside(cx: &mut VisualTestContext, width: f32, height: f32) {
    let window = Bounds::new(point(px(0.), px(0.)), size(px(width), px(height)));
    for part in ["mod-window-notes-title", "mod-window-notes-corner"] {
        let part_bounds = drawn(cx, part);
        assert_eq!(part_bounds.intersect(&window), part_bounds, "{part}");
        assert!(part_bounds.size.width > px(0.), "{part}");
    }
}

#[gpui::test]
fn issue_849_a_mods_window_is_resized_kept_and_never_out_of_reach(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let window = "mod-window-notes";
    assert_eq!(rect(drawn(cx, window)), [550., 350., 400., 300.]);
    drag(cx, "mod-window-notes-corner", (-100., -50.));
    let resized = [550., 350., 300., 250.];
    assert_eq!(rect(drawn(cx, window)), resized);
    // Another publication leaves it, and so does opening it again.
    publish(&view, cx, 2, true);
    assert_eq!(rect(drawn(cx, window)), resized);
    publish(&view, cx, 3, false);
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 4, true);
    assert_eq!(rect(drawn(cx, window)), resized);
    // Its title moves it, and it stops at the edge.
    drag(cx, "mod-window-notes-title", (-50., 20.));
    assert_eq!(rect(drawn(cx, window)), [500., 370., 300., 250.]);
    drag(cx, "mod-window-notes-title", (900., 900.));
    inside(cx, 1000., 700.);
    // The app's window becomes smaller, as in Stage Manager.
    cx.simulate_resize(size(px(600.), px(500.)));
    cx.run_until_parked();
    inside(cx, 600., 500.);
    assert_eq!(rect(drawn(cx, window))[2..], [300., 250.]);
    cx.simulate_resize(size(px(260.), px(200.)));
    cx.run_until_parked();
    inside(cx, 260., 200.);
}

#[gpui::test]
fn issue_849_a_finger_resizes_the_window_and_the_terminal_keeps_out(cx: &mut TestAppContext) {
    let (view, cx) = terminal(cx);
    publish(&view, cx, 1, true);
    let from = drawn(cx, "mod-window-notes-corner").center();
    let steps = [
        (TouchPhase::Started, 0.),
        (TouchPhase::Moved, -30.),
        (TouchPhase::Moved, -60.),
        (TouchPhase::Ended, -60.),
    ];
    for (phase, by) in steps {
        cx.simulate_event(TouchEvent {
            id: TouchId(3),
            phase,
            position: from + point(px(by), px(by)),
            predicted_position: None,
            force: None,
        });
        cx.run_until_parked();
    }
    let window = "mod-window-notes";
    assert_eq!(rect(drawn(cx, window)), [550., 350., 340., 240.]);
    view.update(cx, |this, _| {
        assert!(this.shell.mod_windows.drag.is_none());
        assert!(this.handoff.selection.is_none(), "no selection under it");
    });
    // A tap in it is the mod's.
    let at = drawn(cx, window).origin + point(px(20.), px(metric::TOUCH + 20.));
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    let events = view.update(cx, |this, _| {
        assert!(this.handoff.selection.is_none(), "no selection under it");
        assert_eq!(this.shell.mod_view.events.len(), 0);
        this.shell.mod_windows.open[0].state.events.drain()
    });
    let sent: Vec<_> = events
        .iter()
        .map(|event| (event.generation, event.target, event.callback, event.kind))
        .collect();
    assert_eq!(sent, [(11, 1, 9, EventKind::Click)]);
    // Close holds until the mod opens it anew.
    let close = drawn(cx, "mod-window-notes-close").center();
    cx.simulate_click(close, Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 2, true);
    assert!(cx.debug_bounds(window).is_none());
    publish(&view, cx, 3, false);
    publish(&view, cx, 4, true);
    assert_eq!(rect(drawn(cx, window)), [550., 350., 340., 240.]);
}
