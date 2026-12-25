//! The terminal under a ring that turns: the root keeps the app's last
//! drawing between the ring's frames, and what the terminal does by its own
//! clock, or by how often it is painted, goes on as without a ring.
use super::{
    working_ring::{frame, turning},
    working_still::Costs,
    *,
};
use crate::terminal_painter::{picture, placed};
use sheprd_client::{
    ClientEvent,
    protocol::{CursorState, PaneSurfaceFrame},
};

/// Between two frames of the display, in milliseconds.
const STEP: u64 = 8;

/// The host publishes the surface on screen with `edit`; the mailbox has it.
fn publish(
    view: &Entity<Smoke>,
    cx: &mut VisualTestContext,
    edit: impl FnOnce(&mut PaneSurfaceFrame),
) {
    view.update(cx, |this, _| {
        let mut live = this
            .terminal
            .link
            .inbox
            .lock()
            .unwrap_or_else(|e| panic!("inbox: {e}"));
        let shown = this.terminal.live.surface.as_deref();
        let mut surface = shown.cloned().unwrap_or_else(|| panic!("surface"));
        surface.surface_revision += 1;
        edit(&mut surface);
        live.apply(ClientEvent::Surface(Arc::new(surface)));
    });
}

fn poll(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    view.update(cx, |this, cx| this.poll_terminal(cx));
    cx.run_until_parked();
}

fn cursor(shape: u8, visible: bool) -> Option<CursorState> {
    Some(CursorState {
        x: 2,
        y: 1,
        visible,
        shape,
    })
}

/// Whether the filled cursor is on screen.
fn lit(cx: &mut VisualTestContext) -> bool {
    let color = gpui::Background::from(gpui::rgba(0xd8dee980));
    cx.update(|window, _| {
        let quads = window.painted_quads();
        quads.iter().any(|quad| quad.background == color)
    })
}

fn focused(cx: &mut TestAppContext) -> (Entity<Smoke>, Costs, &mut VisualTestContext) {
    let (view, costs, cx) = turning(cx);
    cx.update(|window, cx| {
        view.update(cx, |this, cx| this.terminal_focus.focus(window, cx));
    });
    cx.run_until_parked();
    (view, costs, cx)
}

/// The blink (#1121) changes when it is due, draws the app for that alone,
/// and a key lights it at once.
#[gpui::test]
fn the_cursor_blinks_under_a_turning_ring(cx: &mut TestAppContext) {
    let (view, costs, cx) = focused(cx);
    view.update(cx, |this, _| this.terminal_look.cursor_blink = true);
    publish(&view, cx, |surface| surface.frame.cursor = cursor(0, true));
    poll(&view, cx);
    assert!(lit(cx));
    let (_, before) = costs.now(&view, cx);
    let mut seen = vec![true];
    // Four halves of 600 ms, and a little.
    for _ in 0..305 {
        assert_eq!(frame(cx, STEP).1.len(), 1, "the ring goes on");
        seen.push(lit(cx));
    }
    let changes: Vec<_> = (1..seen.len())
        .filter(|n| seen[*n] != seen[n - 1])
        .collect();
    assert_eq!(changes.len(), 4, "{changes:?}");
    for (n, at) in changes.iter().enumerate() {
        let due = 600 / STEP as usize * (n + 1);
        assert!(at.abs_diff(due) <= 2, "change {n} in frame {at}, due {due}");
    }
    let (_, after) = costs.now(&view, cx);
    assert_eq!(after - before, 4, "one drawing of the app a change");
    for _ in 0..80 {
        frame(cx, STEP);
    }
    assert!(!lit(cx), "dark");
    cx.simulate_keystrokes("a");
    assert!(lit(cx), "typing lights it before any frame of the ring");
}

/// A program's pictures (#22, #661) go by how often the terminal is painted:
/// the ring's frames neither age one on screen nor keep one that went.
#[gpui::test]
fn pictures_are_released_under_a_turning_ring(cx: &mut TestAppContext) {
    let (view, costs, cx) = turning(cx);
    let resident = |cx: &mut VisualTestContext, image: &Arc<gpui::RenderImage>| {
        cx.update(|window, _| window.has_image_atlas_entry(image))
    };
    let drawn = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.terminal.painter.kept_textures())
    };
    let mut seen = Vec::<Arc<gpui::RenderImage>>::new();
    for id in 1..=12 {
        let next = picture(id, 8, 8);
        publish(&view, cx, |surface| {
            surface.panes.clear();
            surface.graphics.placements = vec![placed(&next, 1, 1)];
        });
        view.update(cx, |this, _| {
            let mut live = this
                .terminal
                .link
                .inbox
                .lock()
                .unwrap_or_else(|e| panic!("inbox: {e}"));
            live.surface_images = Arc::new([next].into_iter().collect());
        });
        poll(&view, cx);
        // Decoded, and drawn in place of the one before.
        for _ in 0..3 {
            frame(cx, STEP);
        }
        redraw(&view, cx);
        let kept = drawn(cx);
        let [now] = &kept[..] else {
            panic!("picture {id}: {} kept", kept.len());
        };
        assert!(seen.iter().all(|old| old.id != now.id), "picture {id}");
        for old in &seen {
            assert!(!resident(cx, old), "one before picture {id} stayed");
        }
        let before = costs.now(&view, cx);
        for _ in 0..200 {
            frame(cx, STEP);
        }
        assert_eq!(costs.now(&view, cx), before, "the ring drew the app");
        assert_eq!(drawn(cx).len(), 1);
        assert!(resident(cx, now), "picture {id} left the screen");
        seen.push(now.clone());
    }
    publish(&view, cx, |surface| surface.graphics.placements.clear());
    view.update(cx, |this, _| this.terminal.live = Default::default());
    redraw(&view, cx);
    for old in &seen {
        assert!(!resident(cx, old), "outlived the terminal's frame");
    }
}

/// A window that moves is drawn at each step and asks for one size at its
/// rest (#2140, #1293).
#[gpui::test]
fn a_moving_window_asks_for_one_size_under_a_turning_ring(cx: &mut TestAppContext) {
    let (view, _, cx) = turning(cx);
    let asked = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let size = this.terminal.size.unwrap_or_else(|| panic!("no size"));
            size.surface_size
        })
    };
    let drawn = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.terminal.geometry.grid.size.width)
    };
    let first = asked(cx);
    for step in 1..=10 {
        let before = drawn(cx);
        cx.simulate_resize(size(px(1200. - 10. * step as f32), px(1000.)));
        cx.run_until_parked();
        assert_eq!(drawn(cx), before - px(10.), "step {step} is not drawn");
        frame(cx, STEP);
        frame(cx, STEP);
        assert_eq!(asked(cx), first, "a size on the way");
    }
    let mut frames = 0;
    while asked(cx) == first {
        frame(cx, STEP);
        frames += 1;
        assert!(frames < 100, "the window rests and nothing asks");
    }
    assert!((15..=20).contains(&frames), "asked after {frames} frames");
    let last = asked(cx);
    assert!(last.cols < first.cols);
    for _ in 0..50 {
        frame(cx, STEP);
        assert_eq!(asked(cx), last);
    }
}

/// Output is drawn when it arrives (#699), and a cursor hidden for a moment
/// stays (#8), in the ring's frames too.
#[gpui::test]
fn output_and_a_held_cursor_are_drawn_under_a_turning_ring(cx: &mut TestAppContext) {
    let (view, _, cx) = focused(cx);
    cx.executor().allow_parking();
    view.update(cx, |this, _| this.output.in_tests = true);
    publish(&view, cx, |surface| surface.frame.cursor = cursor(2, true));
    redraw(&view, cx);
    let bell = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| this.terminal.link.output.stored());
        // No clock and no poll.
        cx.run_until_parked();
    };
    let shown = |cx: &mut VisualTestContext| {
        view.read_with(cx, |this, _| {
            let surface = this.terminal.live.surface.as_ref();
            surface.map(|surface| surface.surface_revision)
        })
    };
    let before = shown(cx);
    bell(cx);
    assert!(shown(cx) > before, "the output waits for the poll");
    assert!(lit(cx), "and is on screen");

    for _ in 0..3 {
        frame(cx, STEP);
    }
    publish(&view, cx, |surface| surface.frame.cursor = cursor(2, false));
    bell(cx);
    frame(cx, STEP);
    assert!(lit(cx), "hidden for a moment");
    std::thread::sleep(crate::live::cursor_hold::HOLD);
    poll(&view, cx);
    frame(cx, STEP);
    assert!(!lit(cx), "hidden for good");
}
