//! What size the computer is asked for while the window changes its own:
//! herdr-app #1293 (a dragged edge) and #2140 (a program that draws its whole
//! conversation again at every size).
use super::{SETTLED, settled};
use crate::{app::Smoke, core_mock, mock_peer};
use gpui::{Edges, Entity, TestAppContext, VisualTestContext, WindowInsets, px, size};
use sheprd_client::protocol::{ClientMessage, ClientSurfaceSize};
use std::{
    sync::mpsc::Receiver,
    time::{Duration, Instant},
};

const FRAME: Duration = Duration::from_millis(16);

type Wire = Receiver<ClientMessage>;

/// Polls the terminal, in real time, until `done`; the test's clock rests.
fn until(view: &Entity<Smoke>, cx: &mut VisualTestContext, what: &str, done: fn(&Smoke) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        cx.run_until_parked();
        if view.update(cx, |this, cx| {
            this.poll_terminal(cx);
            done(this)
        }) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// The frame shown has the size asked for.
fn fits(this: &Smoke) -> bool {
    let asked = this.terminal.size.map(|size| size.surface_size);
    let shown = this.terminal.live.surface.as_ref();
    shown.map(|surface| (surface.frame.width, surface.frame.height))
        == asked.map(|size| (size.cols, size.rows))
        && asked.is_some()
}

/// A Herdr 1 terminal drawn in a window of `width` x `height`.
fn connected(
    cx: &mut TestAppContext,
    (width, height): (f32, f32),
) -> (Entity<Smoke>, &mut VisualTestContext, Wire) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(width), px(height)));
    let (client, wire) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("settle");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    until(&view, cx, "the first size", fits);
    assert_eq!(sent(&wire).len(), 1, "a new terminal is sized at once");
    (view, cx, wire)
}

/// The sizes the peer was asked for since the last call.
fn sent(wire: &Wire) -> Vec<ClientSurfaceSize> {
    let mut sizes = Vec::new();
    while let Ok(message) = wire.recv_timeout(Duration::from_millis(150)) {
        if let ClientMessage::ClientShellResize { surface_size, .. } = message {
            sizes.push(surface_size);
        }
    }
    sizes
}

fn asked(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> ClientSurfaceSize {
    view.read_with(cx, |this, _| {
        let size = this.terminal.size.unwrap_or_else(|| panic!("no size"));
        size.surface_size
    })
}

/// Draws the window `width` wide; the terminal must still be on screen.
fn step(view: &Entity<Smoke>, cx: &mut VisualTestContext, width: f32, height: f32) {
    let before = view.read_with(cx, |this, _| this.terminal.geometry.grid.size);
    cx.simulate_resize(size(px(width), px(height)));
    cx.run_until_parked();
    view.read_with(cx, |this, _| {
        assert_ne!(this.terminal.geometry.grid.size, before, "not drawn");
        assert!(this.terminal.coherent_frame().is_some(), "no frame drawn");
        assert!(this.terminal.input.ready, "typing waits for no size");
    });
}

#[gpui::test]
fn issue_2140_a_moving_edge_asks_for_one_size(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, (1376., 1032.));
    let first = asked(&view, cx);
    for n in 1..=10 {
        step(&view, cx, 1376. - 10. * n as f32, 1032.);
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
    }
    assert_eq!(sent(&wire), [], "a size on the way");
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    let last = asked(&view, cx);
    assert!(last.cols < first.cols, "{last:?}");
    assert_eq!(sent(&wire), [last]);
    until(&view, cx, "the new size is drawn", fits);
}

/// The software keyboard slides in: only the bottom inset moves.
#[gpui::test]
fn issue_2140_the_keyboard_asks_for_one_size(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, (1376., 1032.));
    let first = asked(&view, cx);
    for height in [100., 250., 400., 450.] {
        view.update(cx, |this, cx| {
            this.shell.fit.insets = Some(WindowInsets {
                ime: Edges {
                    bottom: px(height),
                    ..Edges::default()
                },
                ..WindowInsets::default()
            });
            cx.notify();
        });
        cx.run_until_parked();
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
    }
    assert_eq!(sent(&wire), [], "a size on the way");
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    let last = asked(&view, cx);
    assert!(last.rows < first.rows, "{last:?}");
    assert_eq!(sent(&wire), [last]);
}

/// The user holds the edge still, for longer than a window that rests.
#[gpui::test]
fn issue_1293_a_held_edge_asks_for_no_size(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, (1194., 834.));
    let drag = |cx: &mut VisualTestContext, dragging: bool| {
        view.update(cx, |this, cx| {
            this.shell.settle.dragging = dragging;
            cx.notify();
        });
        cx.run_until_parked();
    };
    drag(cx, true);
    for width in [1150., 1100., 1050., 1000.] {
        step(&view, cx, width, 834.);
        cx.executor().advance_clock(SETTLED * 3);
        cx.run_until_parked();
    }
    assert_eq!(sent(&wire), [], "a size under the finger");
    drag(cx, false);
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    let last = asked(&view, cx);
    assert_eq!(sent(&wire), [last]);
    until(&view, cx, "the new size is drawn", fits);

    // Dragged and brought back: nothing changed.
    drag(cx, true);
    for width in [1100., 1194., 1000.] {
        step(&view, cx, width, 834.);
        cx.executor().advance_clock(SETTLED * 3);
        cx.run_until_parked();
    }
    drag(cx, false);
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    assert_eq!(asked(&view, cx), last);
    assert_eq!(sent(&wire), [], "the size it had");
}

/// The app's own change is one step, not a movement.
#[gpui::test]
fn issue_2140_the_sidebar_changes_the_size_at_once(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, (1376., 1032.));
    view.update(cx, |this, cx| {
        this.toggle_sidebar();
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(sent(&wire), [asked(&view, cx)]);
}

/// Herdr 2 sizes the panes itself, from the column it is told about.
#[gpui::test]
fn issue_2140_a_herdr2_terminal_takes_one_size_too(cx: &mut TestAppContext) {
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    let host = core_mock::Host::default();
    let (backend, _wire) = host.recorded(false).unwrap_or_else(|e| panic!("peer: {e}"));
    view.update(cx, |this, cx| {
        this.select_host("settle-core");
        this.connect_core_using(cx, move |_| Ok(backend));
    });
    until(&view, cx, "the first size", fits);
    let terminal = view.read_with(cx, |this, _| {
        let surface = this.terminal.live.surface.as_ref();
        surface.unwrap_or_else(|| panic!("frame")).panes[0]
            .pane_id
            .clone()
    });
    // The worker's last Resize may still be on its way.
    std::thread::sleep(Duration::from_millis(150));
    host.sizes().clear();
    let first = asked(&view, cx);
    let column = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.shell.single_pane.mailbox().latest())
    };
    let wide = column(cx);
    assert!(wide.is_some());
    for n in 1..=10 {
        cx.simulate_resize(size(px(1376. - 40. * n as f32), px(1032.)));
        cx.run_until_parked();
        // Which panes fit goes with the size, not before it.
        assert_eq!(column(cx), wide, "step {n}");
        cx.executor().advance_clock(FRAME);
        cx.run_until_parked();
    }
    std::thread::sleep(Duration::from_millis(150));
    assert_eq!(host.sizes().sent(&terminal), [], "a size on the way");
    cx.executor().advance_clock(SETTLED);
    until(&view, cx, "the new size is drawn", fits);
    let last = asked(&view, cx);
    assert!(last.cols < first.cols);
    assert_ne!(column(cx), wide);
    std::thread::sleep(Duration::from_millis(150));
    let sizes = host.sizes().sent(&terminal);
    assert!(!sizes.is_empty());
    assert!(
        sizes.iter().all(|sent| sent.size == (last.cols, last.rows)),
        "{last:?}: {sizes:?}"
    );
}

/// Another host is opened under the finger, and the first one shown again:
/// neither may stay at a size on the way.
#[gpui::test]
fn issue_1293_hosts_changed_during_the_drag_take_the_last_size(cx: &mut TestAppContext) {
    let (view, cx, first) = connected(cx, (1194., 834.));
    let drag = |cx: &mut VisualTestContext, dragging: bool| {
        view.update(cx, |this, cx| {
            this.shell.settle.dragging = dragging;
            cx.notify();
        });
        cx.run_until_parked();
    };
    drag(cx, true);
    step(&view, cx, 1100., 834.);
    let (client, second) =
        mock_peer::connect_recorded(1).unwrap_or_else(|e| panic!("private peer: {e}"));
    view.update(cx, |this, _| {
        this.select_host("opened");
        let generation = this.terminal.link.reset();
        this.terminal.link.install(generation, Ok(client));
        this.terminal.open = true;
    });
    until(&view, cx, "a new terminal is sized at once", fits);
    sent(&second);
    step(&view, cx, 1000., 834.);
    view.update(cx, |this, cx| {
        this.select_host("settle");
        cx.notify();
    });
    cx.run_until_parked();
    drag(cx, false);
    settled(cx);
    until(&view, cx, "the last size is drawn", fits);
    // What the window's width gives, not what the terminal remembers.
    let last = view.read_with(cx, |this, _| {
        let grid = this.terminal.geometry;
        (f32::from(grid.grid.size.width) / grid.cell_width) as u16
    });
    assert_eq!(asked(&view, cx).cols, last);
    for (wire, name) in [(&first, "shown again"), (&second, "left")] {
        assert_eq!(
            sent(wire).last().map(|size| size.cols),
            Some(last),
            "{name}"
        );
    }
}

/// herdr-app #66: a new line height is one step, sent at once; while an edge
/// moves it waits for the size the window ends with.
#[gpui::test]
fn issue_66_a_line_height_waits_only_for_a_moving_window(cx: &mut TestAppContext) {
    let (view, cx, wire) = connected(cx, (1376., 1032.));
    let set = |line_height, cx: &mut VisualTestContext| {
        view.update(cx, |this, cx| {
            this.terminal.font.line_height = line_height;
            cx.notify();
        });
        cx.run_until_parked();
    };
    let usual = asked(&view, cx);
    set(1.2, cx);
    let loose = asked(&view, cx);
    assert!(loose.rows < usual.rows);
    assert_eq!(sent(&wire), [loose], "at once");
    until(&view, cx, "the loose size is drawn", fits);

    step(&view, cx, 1200., 1032.);
    set(0.8, cx);
    assert_eq!(sent(&wire), [], "the edge moves");
    cx.executor().advance_clock(SETTLED);
    cx.run_until_parked();
    let last = asked(&view, cx);
    assert!(last.rows > usual.rows && last.cols < usual.cols);
    assert_eq!(sent(&wire), [last]);
}
