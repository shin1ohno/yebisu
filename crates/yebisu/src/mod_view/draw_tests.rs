//! R3 and R5 to R8 drawn with GPUI: element frames inside a 320 x 600 region
//! at (100, 50), and the event targets taps and keys produce.
use super::fixtures::{Session, dim, method, publication, style, with};
use super::*;
use crate::motion::Motions;
use gpui::{
    Bounds, Context, Entity, Modifiers, Pixels, Render, TestAppContext, VisualTestContext, Window,
    div, prelude::*, px, size,
};
use std::rc::Rc;
use yebisu_mod_wire::{Argument, Component, Node, Op};

pub(super) const SLOT_X: f32 = 100.;
pub(super) const SLOT_Y: f32 = 50.;
pub(super) const SLOT_W: f32 = 320.;
pub(super) const SLOT_H: f32 = 600.;

/// Draws one region at the slot rectangle, as the shell does for M2.
pub(super) struct Host {
    pub(super) state: ModViewState,
    /// The region's size.
    pub(super) size: (f32, f32),
    pub(super) opened: Vec<String>,
    pub(super) motions: Motions,
}

impl Host {
    pub(super) fn of(state: ModViewState) -> Self {
        Self {
            state,
            size: (SLOT_W, SLOT_H),
            opened: Vec::new(),
            motions: Motions::default(),
        }
    }
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.motions.clear();
        let focus = self
            .state
            .focus
            .get_or_insert_with(|| cx.focus_handle())
            .clone();
        let weak = cx.entity().downgrade();
        let route: Route = Rc::new(move |hit, _, cx| {
            weak.update(cx, |this, cx| {
                if let Hit::Link(link, LinkPress::Click(true)) = &hit {
                    this.opened.push(link.url.clone());
                }
                deliver(&mut this.state, hit, cx);
                cx.notify();
            })
            .ok();
        });
        let place = Region {
            width: self.size.0,
            height: self.size.1,
        };
        let region = slot(&self.state, place, &self.motions, &focus, route);
        div().size_full().relative().child(
            div()
                .absolute()
                .left(px(SLOT_X))
                .top(px(SLOT_Y))
                .w(px(self.size.0))
                .h(px(self.size.1))
                .child(region),
        )
    }
}

pub(super) fn host(
    cx: &mut TestAppContext,
    fixture: Fixture,
) -> (Entity<Host>, &mut VisualTestContext) {
    let scene = fixture
        .adopt()
        .unwrap_or_else(|e| panic!("{}: {e}", fixture.name()));
    host_scene(cx, scene)
}

pub(super) fn host_scene(
    cx: &mut TestAppContext,
    scene: Scene,
) -> (Entity<Host>, &mut VisualTestContext) {
    let (view, cx) = cx.add_window_view(|_, _| {
        let mut state = ModViewState::default();
        state.install(Ok(scene));
        Host::of(state)
    });
    cx.simulate_resize(size(px(800.), px(800.)));
    cx.run_until_parked();
    (view, cx)
}

pub(super) fn bounds(cx: &mut VisualTestContext, index: usize) -> Bounds<Pixels> {
    // debug_bounds takes a 'static selector; tests name a handful of nodes.
    let name: &'static str = Box::leak(format!("mod-node-{index}").into_boxed_str());
    cx.debug_bounds(name)
        .unwrap_or_else(|| panic!("{name} not painted"))
}

/// x, y, width, height relative to the region's origin.
pub(super) fn frame(cx: &mut VisualTestContext, index: usize) -> (f32, f32, f32, f32) {
    let b = bounds(cx, index);
    (
        f32::from(b.origin.x) - SLOT_X,
        f32::from(b.origin.y) - SLOT_Y,
        f32::from(b.size.width),
        f32::from(b.size.height),
    )
}

fn tap(cx: &mut VisualTestContext, index: usize) {
    let at = bounds(cx, index).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn events(view: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<(usize, u64, EventKind)> {
    view.update(cx, |host, _| {
        host.state
            .events
            .drain()
            .into_iter()
            .map(|e| (e.target, e.callback, e.kind))
            .collect()
    })
}

#[gpui::test]
fn r3_counter_column_stacks_with_padding_and_gap(cx: &mut TestAppContext) {
    let (_view, cx) = host(cx, Fixture::Counter);
    assert_eq!(frame(cx, 0), (0., 0., SLOT_W, SLOT_H));
    assert_eq!(frame(cx, 1), (12., 12., SLOT_W - 24., 24.));
    assert_eq!(frame(cx, 2), (12., 44., SLOT_W - 24., 44.));
    assert_eq!(frame(cx, 3), (12., 44., 96., 44.));
    assert_eq!(frame(cx, 4), (116., 44., 96., 44.));
}

#[gpui::test]
fn r3_status_row_places_cells_left_to_right_centred(cx: &mut TestAppContext) {
    let (_view, cx) = host(cx, Fixture::Status);
    assert_eq!(frame(cx, 0), (0., 0., SLOT_W, SLOT_H));
    let y = (SLOT_H - 28.) / 2.;
    assert_eq!(frame(cx, 1), (4., y, 80., 28.));
    assert_eq!(frame(cx, 2), (88., y, 80., 28.));
    assert_eq!(frame(cx, 3), (172., y, 80., 28.));
}

#[gpui::test]
fn r3_form_field_takes_the_full_width(cx: &mut TestAppContext) {
    let (_view, cx) = host(cx, Fixture::Form);
    assert_eq!(frame(cx, 1), (8., 8., SLOT_W - 16., 20.));
    assert_eq!(frame(cx, 2), (8., 34., SLOT_W - 16., 36.));
    assert_eq!(frame(cx, 3).1, 34.);
    assert_eq!(frame(cx, 4), (8., 76., 80., 36.));
}

#[gpui::test]
fn r3_nested_padding_accumulates(cx: &mut TestAppContext) {
    let (_view, cx) = host(cx, Fixture::Nested);
    assert_eq!(frame(cx, 1), (16., 16., SLOT_W - 32., 48.));
    assert_eq!(frame(cx, 2), (24., 24., 64., 32.));
}

#[gpui::test]
fn r5_taps_report_their_node_index_in_tap_order(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Counter);
    tap(cx, 4);
    tap(cx, 3);
    tap(cx, 3);
    assert_eq!(
        events(&view, cx),
        [
            (4, 8, EventKind::Click),
            (3, 7, EventKind::Click),
            (3, 7, EventKind::Click)
        ]
    );
}

#[gpui::test]
fn r5_a_tap_inside_a_callback_node_targets_that_node(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Form);
    // Node 3 is the text inside the field (node 2); only node 2 has callbacks.
    tap(cx, 3);
    assert_eq!(events(&view, cx), [(2, 11, EventKind::Click)]);
}

#[gpui::test]
fn r6_taps_outside_every_callback_node_queue_nothing(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Status);
    for index in 0..4 {
        tap(cx, index);
    }
    assert!(events(&view, cx).is_empty());
}

#[gpui::test]
fn r6_a_tap_on_the_counters_label_queues_nothing(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Counter);
    tap(cx, 1);
    tap(cx, 0);
    assert!(events(&view, cx).is_empty());
}

#[gpui::test]
fn r5_the_innermost_callback_node_takes_the_tap_alone(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Nested);
    // The button (node 2, click 21) sits in a tappable box (node 1, click 20).
    tap(cx, 2);
    assert_eq!(events(&view, cx), [(2, 21, EventKind::Click)]);
    let inner = bounds(cx, 1);
    let beside = gpui::point(inner.right() - px(4.), inner.center().y);
    cx.simulate_click(beside, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(events(&view, cx), [(1, 20, EventKind::Click)]);
    // The outer box (node 0) has no callback: its padding queues nothing.
    let outer = bounds(cx, 0);
    cx.simulate_click(
        outer.origin + gpui::point(px(4.), px(4.)),
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert!(events(&view, cx).is_empty());
}

#[gpui::test]
fn r7_keys_reach_the_tapped_field_and_not_before(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Form);
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    assert!(events(&view, cx).is_empty());
    tap(cx, 2);
    cx.simulate_keystrokes("b c");
    cx.run_until_parked();
    let keys = view.update(cx, |host, _| {
        host.state
            .events
            .drain()
            .into_iter()
            .map(|e| (e.target, e.callback, e.kind, e.key))
            .collect::<Vec<_>>()
    });
    assert_eq!(
        keys,
        [
            (2, 11, EventKind::Click, None),
            (2, 12, EventKind::Key, Some("b".into())),
            (2, 12, EventKind::Key, Some("c".into())),
        ]
    );
}

#[gpui::test]
fn r8_a_faded_region_still_draws_but_takes_no_taps_or_keys(cx: &mut TestAppContext) {
    let (view, cx) = host(cx, Fixture::Form);
    tap(cx, 2);
    assert_eq!(events(&view, cx), [(2, 11, EventKind::Click)]);
    view.update(cx, |host, cx| {
        host.state.faded = true;
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(frame(cx, 4), (8., 76., 80., 36.));
    tap(cx, 4);
    cx.simulate_keystrokes("a");
    cx.run_until_parked();
    assert!(events(&view, cx).is_empty());
}

/// `#[gpui::test]` drops a returned error, so these tests panic with it.
pub(super) fn ok<T>(result: Result<T>) -> T {
    result.unwrap_or_else(|e| panic!("{e}"))
}

/// Adopts `nodes` through the renderer and draws them.
pub(super) fn host_nodes(
    cx: &mut TestAppContext,
    nodes: Vec<Node>,
) -> (Entity<Host>, &mut VisualTestContext) {
    let publish = ok(publication(1, 1, nodes));
    host_scene(cx, ok(ok(Session::new()).adopt(publish)))
}

#[gpui::test]
fn issue_929_a_growing_child_fills_what_its_siblings_leave(cx: &mut TestAppContext) {
    let (_view, cx) = host_nodes(
        cx,
        vec![
            with(
                Component::VFlex,
                None,
                &[1, 4],
                vec![ok(style("size_full"))],
            ),
            with(Component::VFlex, None, &[2], vec![ok(style("flex_1"))]),
            // A second link of the chain, and a child as high as its parent.
            with(Component::VFlex, None, &[3], vec![ok(style("flex_1"))]),
            with(
                Component::Text,
                Some("top"),
                &[],
                vec![ok(style("size_full"))],
            ),
            with(Component::Div, None, &[], vec![dim("h", 40.)]),
        ],
    );
    let rest = (0., 0., SLOT_W, SLOT_H - 40.);
    assert_eq!(frame(cx, 1), rest);
    assert_eq!(frame(cx, 2), rest);
    assert_eq!(frame(cx, 3), rest);
    assert_eq!(frame(cx, 4), (0., SLOT_H - 40., SLOT_W, 40.));
}

/// The colours the window painted at the region's whole rectangle.
fn region_fills(cx: &mut VisualTestContext) -> Vec<gpui::Background> {
    let region = bounds(cx, 0);
    cx.update(|window, _| {
        let region = region.scale(window.scale_factor());
        let quads = window.painted_quads().into_iter();
        quads
            .filter(|quad| quad.bounds == region)
            .map(|quad| quad.background)
            .collect()
    })
}

#[gpui::test]
fn issue_1840_a_translucent_colour_reaches_the_window(cx: &mut TestAppContext) {
    for (value, painted) in [("#ffffff80", 0xFFFF_FF80), ("#22aa33", 0x22AA_33FF)] {
        let bg = Op::ParamStyle {
            name: "bg".into(),
            args: vec![Argument::Text(value.into())],
        };
        let ops = vec![ok(style("size_full")), bg];
        let (_view, cx) = host_nodes(cx, vec![with(Component::Div, None, &[], ops)]);
        assert_eq!(region_fills(cx), [gpui::rgba(painted).into()], "{value}");
    }
}

#[gpui::test]
fn issue_1643_a_refused_mods_last_view_is_dimmed(cx: &mut TestAppContext) {
    let bg = Op::ParamStyle {
        name: "bg".into(),
        args: vec![Argument::Text("#ffffff".into())],
    };
    let ops = vec![ok(style("size_full")), bg];
    let (view, cx) = host_nodes(cx, vec![with(Component::Div, None, &[], ops)]);
    let alpha = |cx: &mut VisualTestContext| {
        let fills = region_fills(cx);
        assert_eq!(fills.len(), 1, "{fills:?}");
        fills[0].as_solid().map_or(0., |color| color.a)
    };
    assert_eq!(alpha(cx), 1.);
    view.update(cx, |host, cx| {
        host.state.install(Err(Error::NoView));
        cx.notify();
    });
    cx.run_until_parked();
    let dimmed = alpha(cx);
    assert!((0.2..0.7).contains(&dimmed), "{dimmed}");
}

/// A column of `rows` nodes, each made by `row` from its index.
fn column(rows: usize, gap: f64, row: impl Fn(usize) -> Node) -> Scene {
    let children = (1..=rows).collect::<Vec<_>>();
    let fill = style("size_full").unwrap_or_else(|e| panic!("{e}"));
    let mut ops = vec![fill];
    if gap > 0. {
        ops.push(dim("gap", gap));
    }
    let mut nodes = vec![with(Component::VFlex, None, &children, ops)];
    nodes.extend((1..=rows).map(row));
    publication(1, 1, nodes)
        .and_then(|publish| Session::new()?.adopt(publish))
        .unwrap_or_else(|e| panic!("{e}"))
}

pub(super) fn scene_host(
    cx: &mut TestAppContext,
    scene: Scene,
) -> (Entity<Host>, &mut VisualTestContext) {
    let (view, cx) = host(cx, Fixture::Counter);
    install(&view, cx, scene);
    (view, cx)
}

fn install(view: &Entity<Host>, cx: &mut VisualTestContext, scene: Scene) {
    view.update(cx, |host, cx| {
        host.state.install(Ok(scene));
        cx.notify();
    });
    cx.run_until_parked();
}

fn drawn(cx: &mut VisualTestContext, index: usize) -> Option<Bounds<Pixels>> {
    cx.debug_bounds(Box::leak(format!("mod-node-{index}").into_boxed_str()))
}

fn scroll(cx: &mut VisualTestContext, down: f32) {
    cx.simulate_event(gpui::ScrollEvent {
        position: gpui::point(px(SLOT_X + 50.), px(SLOT_Y + 50.)),
        delta: gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(-down))),
        modifiers: Modifiers::none(),
        touch_phase: gpui::TouchPhase::Moved,
        source: gpui::ScrollSource::Touch,
    });
    cx.run_until_parked();
}

/// Scrolls a region of `rows` rows to its end and checks both ends, with
/// `step` from one row's top to the next one's.
fn reaches_the_end(cx: &mut VisualTestContext, rows: usize, step: f32, height: f32) {
    let count = |cx: &mut VisualTestContext| (1..=rows).filter(|i| drawn(cx, *i).is_some()).count();
    let most = (SLOT_H / step) as usize + 8;
    assert!((10..=most).contains(&count(cx)), "{} rows built", count(cx));
    assert!(drawn(cx, rows).is_none(), "the last row is not built yet");
    assert_eq!(frame(cx, 5), (0., 4. * step, SLOT_W, height));
    scroll(cx, 10. * step);
    assert_eq!(frame(cx, 15).1, 4. * step, "rows keep their places");
    scroll(cx, rows as f32 * step);
    assert!(count(cx) <= most, "{} rows built at the end", count(cx));
    let last = frame(cx, rows);
    assert_eq!(last.1 + last.3, SLOT_H, "the last row ends the region");
    assert!(drawn(cx, 1).is_none());
}

#[gpui::test]
fn issue_512_a_panel_of_1500_rows_builds_the_visible_ones_and_scrolls(cx: &mut TestAppContext) {
    let row = |index: usize| {
        let name = format!("dataset/f{index}.txt");
        with(Component::Text, Some(&name), &[], vec![dim("h", 28.)])
    };
    let (view, cx) = scene_host(cx, column(1500, 0., row));
    assert!(drawn(cx, 1500).is_none());
    scroll(cx, 42_000.);
    let Some(last) = drawn(cx, 1500) else {
        panic!("the last row cannot be reached");
    };
    assert!(f32::from(last.bottom()) <= SLOT_Y + SLOT_H && last.top() > px(SLOT_Y));
    // The same program's next scene keeps the place; another one's does not.
    let mut next = column(1500, 0., row);
    next.pub_rev = 2;
    install(&view, cx, next.clone());
    assert!(drawn(cx, 1500).is_some(), "an update jumps to the top");
    next.generation = 2;
    install(&view, cx, next);
    assert!(drawn(cx, 1).is_some() && drawn(cx, 1500).is_none());
    reaches_the_end(cx, 1500, 28., 28.);
}

#[gpui::test]
fn issue_512_gaps_between_rows_keep_their_places(cx: &mut TestAppContext) {
    let row = |_| with(Component::Text, Some("row"), &[], vec![dim("h", 28.)]);
    let (_view, cx) = scene_host(cx, column(1000, 6., row));
    reaches_the_end(cx, 1000, 34., 28.);
}

/// Rows that leave their height to their text are drawn once to be measured.
#[gpui::test]
fn issue_512_rows_as_tall_as_their_text_scroll_too(cx: &mut TestAppContext) {
    let row = |_| with(Component::Text, Some("row"), &[], vec![]);
    let (view, cx) = scene_host(cx, column(1000, 0., row));
    let height = frame(cx, 1).3;
    // The region draws itself again once its texts are measured.
    next_frame(cx);
    reaches_the_end(cx, 1000, height, height);
    // The program's next scene, whose texts are not measured yet, keeps the
    // place, before and after they are.
    let mut next = column(1000, 0., row);
    next.pub_rev = 2;
    install(&view, cx, next);
    let last = frame(cx, 1000);
    assert_eq!(last.1 + last.3, SLOT_H, "an update jumps to the top");
    next_frame(cx);
    let last = frame(cx, 1000);
    assert_eq!(last.1 + last.3, SLOT_H);
    assert!(drawn(cx, 1).is_none(), "and builds the rows in sight again");
}

fn next_frame(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.simulate_next_frame(cx));
    cx.run_until_parked();
}

/// A short column centred beside a long one starts far down: its rows are
/// built where they are drawn.
#[gpui::test]
fn issue_512_a_centred_column_builds_the_rows_in_sight(cx: &mut TestAppContext) {
    const LONG: usize = 1000;
    const SHORT: usize = 100;
    let text = |_| with(Component::Text, Some("row"), &[], vec![dim("h", 28.)]);
    let (long, short) = (3..3 + LONG, 3 + LONG..3 + LONG + SHORT);
    let stack = |rows: std::ops::Range<usize>| {
        let rows = rows.collect::<Vec<_>>();
        with(Component::VFlex, None, &rows, vec![dim("w", 100.)])
    };
    let center = style("items_center").unwrap_or_else(|e| panic!("{e}"));
    let mut nodes = vec![with(Component::HFlex, None, &[1, 2], vec![center])];
    nodes.extend([stack(long), stack(short.clone())]);
    nodes.extend((0..LONG + SHORT).map(text));
    let scene = publication(1, 1, nodes)
        .and_then(|publish| Session::new()?.adopt(publish))
        .unwrap_or_else(|e| panic!("{e}"));
    let (_view, cx) = scene_host(cx, scene);
    assert!(drawn(cx, short.start).is_none());
    // The short column begins 450 rows down.
    scroll(cx, 450. * 28.);
    assert_eq!(frame(cx, short.start).1, 0.);
    assert!(drawn(cx, short.start + 20).is_some());
    assert!(drawn(cx, short.end - 1).is_none());
}

/// A view that scrolls a part of itself is no taller than the region: its
/// heading stays, whether or not the rows say how tall they are.
#[gpui::test]
fn issue_512_a_view_that_scrolls_a_part_of_itself_keeps_its_heading(cx: &mut TestAppContext) {
    for rows_say in [true, false] {
        let rows = (3..103).collect::<Vec<_>>();
        let named = |name| style(name).unwrap_or_else(|e| panic!("{e}"));
        let part = vec![named("flex_1"), method(tables::SCROLL_Y, vec![])];
        let mut nodes = vec![
            with(Component::VFlex, None, &[1, 2], vec![named("size_full")]),
            with(Component::Text, Some("Files"), &[], vec![dim("h", 30.)]),
            with(Component::Div, None, &rows, part),
        ];
        nodes.extend(rows.iter().map(|_| {
            let height = rows_say.then(|| dim("h", 28.));
            with(
                Component::Text,
                Some("row"),
                &[],
                height.into_iter().collect(),
            )
        }));
        let scene = publication(1, 1, nodes)
            .and_then(|publish| Session::new()?.adopt(publish))
            .unwrap_or_else(|e| panic!("{e}"));
        let (_view, cx) = scene_host(cx, scene);
        next_frame(cx);
        assert_eq!(frame(cx, 2), (0., 30., SLOT_W, SLOT_H - 30.));
        let first = frame(cx, 3).1;
        scroll(cx, 100.);
        assert_eq!(frame(cx, 3).1, first - 100., "the rows scroll");
        assert_eq!(frame(cx, 1).1, 0., "and the heading does not");
    }
}
