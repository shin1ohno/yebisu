//! A mod's looping nodes, drawn by the motion layer over a region that is
//! not built again.
use super::{
    draw::BUILT,
    draw_tests::{Host, bounds, scene_host},
    fixtures::{Session, callback, dim, publication, rgb, with},
    *,
};
use crate::motion::MotionRoot;
use gpui::{Entity, TestAppContext, VisualTestContext};
use std::{cell::Cell, rc::Rc, time::Duration};
use wire::{Argument, Component, Op};

const ROWS: usize = 300;
const LOOPING: usize = ROWS + 1;
const RED: u32 = 0xff0000;

fn method(name: &str, args: Vec<Argument>) -> Op {
    Op::Method {
        name: name.into(),
        args,
    }
}

fn looped(property: &str, from: f64, to: f64, period: f64) -> Op {
    let values = [from, to, period].map(Argument::Number);
    let mut args = vec![Argument::Text(property.into())];
    args.extend(values);
    args.push(Argument::Text("linear".into()));
    method("loop", args)
}

fn adopt(ops: Vec<Op>) -> Result<Scene> {
    let rows = (1..=LOOPING).rev().collect::<Vec<_>>();
    let mut nodes = vec![with(Component::VFlex, None, &rows, vec![])];
    // 1 pt tall, so that every row is in sight.
    nodes.extend((0..ROWS).map(|_| with(Component::Div, None, &[], vec![dim("h", 1.)])));
    nodes.push(with(Component::Div, None, &[], ops));
    Session::new()?.adopt(publication(1, 1, nodes)?)
}

/// How many times the looping node was drawn.
fn red(cx: &mut VisualTestContext) -> usize {
    let red = gpui::Hsla::from(gpui::rgb(RED));
    cx.update(|window, _| {
        let quads = window.painted_quads();
        quads.iter().filter(|q| q.background == red.into()).count()
    })
}

fn left(cx: &mut VisualTestContext, node: usize) -> f32 {
    f32::from(bounds(cx, node).left())
}

/// Puts the host under the app's root view, as the window has it, and counts
/// its `cx.notify` calls.
pub(super) fn under_root(view: &Entity<Host>, cx: &mut VisualTestContext) -> Rc<Cell<usize>> {
    let notified = Rc::new(Cell::new(0));
    let (count, host) = (notified.clone(), view.clone());
    cx.update(|window, cx| {
        cx.observe(&host, move |_, _| count.set(count.get() + 1))
            .detach();
        let motions = host.read(cx).motions.clone();
        window.replace_root(cx, |_, cx| MotionRoot::new(host.into(), motions, cx));
        window.activate_window();
    });
    cx.run_until_parked();
    for _ in 0..3 {
        step(cx, 33);
    }
    notified.set(0);
    notified
}

/// Goes `ms` on, then delivers a frame of the display.
pub(super) fn step(cx: &mut VisualTestContext, ms: u64) {
    cx.executor().advance_clock(Duration::from_millis(ms));
    cx.run_until_parked();
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// herdr-app #1759: beside 300 rows a looping node moves for 1.6 s with none
/// of them built again and no redraw asked of the view that holds them.
#[gpui::test]
fn issue_1759_a_looping_node_moves_without_the_rest_built_again(cx: &mut TestAppContext) {
    let ops = vec![
        dim("w", 40.),
        dim("h", 20.),
        rgb("bg", RED),
        looped("left", 0., 20., 1600.),
    ];
    let scene = adopt(ops).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = scene_host(cx, scene);
    let rest = left(cx, LOOPING);
    let notified = under_root(&view, cx);
    let row = bounds(cx, 1);
    BUILT.set(0);
    let mut seen = Vec::new();
    for _ in 0..49 {
        step(cx, 33);
        seen.push(left(cx, LOOPING) - rest);
        assert_eq!(bounds(cx, 1), row, "a row moved");
        assert_eq!(red(cx), 1, "drawn at rest too");
    }
    assert!(
        (45..=50).contains(&BUILT.get()),
        "{} nodes built in 49 steps of one node",
        BUILT.get()
    );
    assert_eq!(notified.get(), 0, "the region's view was asked to redraw");
    let (least, most) = seen
        .iter()
        .fold((f32::MAX, f32::MIN), |(l, m), x| (l.min(*x), m.max(*x)));
    assert!(least < 1. && most > 19. && most <= 20., "{seen:?}");
    // It swings: never more than one step's way at a time, also at the ends.
    let far = seen
        .windows(2)
        .map(|w| (w[1] - w[0]).abs())
        .fold(0., f32::max);
    assert!(far <= 1., "{far}: {seen:?}");

    // Reduce Motion: at rest, in the region's own drawing.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    cx.run_until_parked();
    BUILT.set(0);
    step(cx, 400);
    step(cx, 400);
    assert_eq!(left(cx, LOOPING), rest);
    assert_eq!(red(cx), 1);
    assert_eq!(BUILT.get(), 0, "steps with Reduce Motion");
}

/// A node that moves is in the layer and, unseen, in its region: a tap where it
/// is now reaches its callback, and only once.
#[gpui::test]
fn issue_1759_a_tap_on_a_moving_node_counts_once(cx: &mut TestAppContext) {
    let ops = vec![
        dim("w", 40.),
        dim("h", 20.),
        callback(tables::ON_CLICK, 7),
        looped("left", 0., 200., 1600.),
    ];
    let scene = adopt(ops).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = scene_host(cx, scene);
    let rest = left(cx, LOOPING);
    under_root(&view, cx);
    for _ in 0..12 {
        step(cx, 33);
    }
    assert!(left(cx, LOOPING) > rest + 40., "it is still at its place");
    let at = bounds(cx, LOOPING).center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
    let taps = view.update(cx, |host, _| host.state.events.drain());
    let taps = taps.into_iter().map(|tap| (tap.target, tap.callback));
    assert_eq!(taps.collect::<Vec<_>>(), [(LOOPING, 7)]);
}

/// The line's data is not trusted: a loop no region could show is refused,
/// and a `transition` is taken without motion.
#[test]
fn issue_1759_a_loop_or_transition_is_checked() {
    let text = |name: &str| Argument::Text(name.into());
    let number = Argument::Number;
    let transition = |property| {
        let args = vec![text(property), number(150.), number(0.), text("linear")];
        method("transition", args)
    };
    for good in [
        looped("opacity", 0.3, 1., 1000.),
        transition("width"),
        looped("height", 8., 20., 100.),
    ] {
        assert!(adopt(vec![good.clone()]).is_ok(), "{good:?}");
    }
    for bad in [
        looped("left", 0., 20., 1.),
        looped("left", 0., 1e30, 1000.),
        looped("rotate", 0., 1., 1000.),
        method("loop", vec![text("left")]),
        transition("colour"),
        method("transition", vec![]),
        method("spring", vec![text("left")]),
    ] {
        assert!(adopt(vec![bad.clone()]).is_err(), "{bad:?}");
    }
}
