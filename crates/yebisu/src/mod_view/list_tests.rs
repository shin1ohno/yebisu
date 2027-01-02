//! #930: a list draws its rows at a definite height wherever a mod puts it.
use super::draw_tests::{Host, SLOT_H, SLOT_W, SLOT_X, SLOT_Y, bounds, frame, host_scene, ok};
use super::fixtures::{Session, callback, dim, publication, style, with, with_list};
use gpui::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use yebisu_mod_wire::{Component, ListKind, ListSizes, Node, Op};

const ROW: f32 = 24.;

/// A list at node `at` after `chain`, with 30 rows after it.
fn list(cx: &mut TestAppContext, chain: Vec<Node>, ops: Vec<Op>) -> Drawn<'_> {
    let at = chain.len();
    let rows: Vec<usize> = (at + 1..at + 31).collect();
    let mut nodes = chain;
    nodes.push(with(Component::List, None, &rows, ops));
    for _ in rows {
        let ops = vec![dim("h", f64::from(ROW)), callback("on_click", 5)];
        nodes.push(with(Component::Text, Some("row"), &[], ops));
    }
    let estimate = ListSizes::Estimate(f64::from(ROW));
    draw(cx, nodes, at, ListKind::Uniform, 30, estimate)
}

type Drawn<'a> = (Entity<Host>, &'a mut VisualTestContext);

fn draw(
    cx: &mut TestAppContext,
    nodes: Vec<Node>,
    at: usize,
    kind: ListKind,
    count: usize,
    sizes: ListSizes,
) -> Drawn<'_> {
    let publish = ok(with_list(
        ok(publication(1, 1, nodes)),
        at,
        kind,
        count,
        sizes,
    ));
    host_scene(cx, ok(ok(Session::new()).adopt(publish)))
}

#[gpui::test]
fn issue_930_a_list_fills_what_its_siblings_leave(cx: &mut TestAppContext) {
    for ops in [
        vec![],
        vec![ok(style("flex_1"))],
        vec![ok(style("size_full"))],
    ] {
        let chain = vec![with(
            Component::VFlex,
            None,
            &[1],
            vec![ok(style("size_full"))],
        )];
        let (_, cx) = list(cx, chain, ops);
        assert_eq!(frame(cx, 1), (0., 0., SLOT_W, SLOT_H));
        assert_eq!(frame(cx, 2), (0., 0., SLOT_W, ROW));
        assert_eq!(frame(cx, 3).1, ROW);
    }
}

#[gpui::test]
fn issue_930_a_list_in_a_chain_without_a_height_still_draws_and_scrolls(cx: &mut TestAppContext) {
    for ops in [
        vec![],
        vec![ok(style("flex_1"))],
        vec![ok(style("size_full"))],
    ] {
        for wrapper in [Component::VFlex, Component::HFlex, Component::Div] {
            // The report's own chain: flex_1 wrappers under a root whose
            // height is its content's.
            let chain = vec![
                with(Component::VFlex, None, &[1], vec![]),
                with(wrapper, None, &[2], vec![ok(style("flex_1"))]),
            ];
            let (view, cx) = list(cx, chain, ops.clone());
            assert_eq!(frame(cx, 2).3, 240., "{wrapper:?} {ops:?}");
            let over = point(px(SLOT_X + 10.), px(SLOT_Y + 10.));
            cx.simulate_event(ScrollEvent {
                position: over,
                delta: ScrollDelta::Pixels(point(px(0.), px(-48.))),
                ..Default::default()
            });
            cx.run_until_parked();
            // Rows 0 and 1 are gone from the frame, and row 2 is at the top.
            assert!(cx.debug_bounds("mod-node-4").is_none());
            assert_eq!(frame(cx, 5).1, 0., "{wrapper:?} {ops:?}");
            // The row now under the finger takes the tap.
            cx.simulate_click(over, Modifiers::none());
            cx.run_until_parked();
            let events = view.update(cx, |host, _| host.state.events.drain());
            assert_eq!(events.iter().map(|e| e.target).collect::<Vec<_>>(), [5]);
        }
    }
}

#[gpui::test]
fn issue_930_a_lists_own_height_and_row_sizes_hold(cx: &mut TestAppContext) {
    let nodes = vec![
        with(Component::VirtualList, None, &[1, 2], vec![dim("h", 150.)]),
        with(
            Component::Text,
            Some("a"),
            &[],
            vec![ok(style("size_full"))],
        ),
        with(
            Component::Text,
            Some("b"),
            &[],
            vec![ok(style("size_full"))],
        ),
    ];
    let sizes = ListSizes::Sizes(vec![30., 50.]);
    let (_, cx) = draw(cx, nodes, 0, ListKind::Virtual, 2, sizes);
    assert_eq!(frame(cx, 0).3, 150.);
    assert_eq!((frame(cx, 1).1, frame(cx, 1).3), (0., 30.));
    assert_eq!((frame(cx, 2).1, frame(cx, 2).3), (30., 50.));
    assert!(cx.debug_bounds("mod-list-unsent-0").is_none());
}

#[gpui::test]
fn issue_930_rows_the_runner_did_not_send_are_said(cx: &mut TestAppContext) {
    let nodes = vec![with(Component::List, None, &[], vec![])];
    let estimate = ListSizes::Estimate(26.);
    let (view, cx) = draw(cx, nodes, 0, ListKind::Measured, 30, estimate);
    assert_eq!(frame(cx, 0).3, 240.);
    let said = cx
        .debug_bounds("mod-list-unsent-0")
        .unwrap_or_else(|| panic!("a blank list says nothing"));
    // "30 rows not loaded" in 16 pt text, 0.6 em a glyph on the test platform,
    // inside the list.
    let words = "30 rows not loaded".len() as f32 * 0.6 * 16.;
    let width = f32::from(said.size.width);
    assert!((width - words).abs() < 1., "{width} is not {words}");
    let list = bounds(cx, 0);
    assert_eq!(said, said.intersect(&list));
    let unsent = view.update(cx, |host, _| {
        let scene = host.state.scene.clone()?;
        Some(scene.node(0)?.list.as_ref()?.unsent)
    });
    assert_eq!(unsent, Some(30));
}

/// A list among more rows than the region holds: the region scrolls over all
/// of them, and the rows out of sight keep their places (issue 512).
#[gpui::test]
fn issue_512_a_list_in_a_tall_region_leaves_the_rows_their_places(cx: &mut TestAppContext) {
    let children: Vec<usize> = std::iter::once(1).chain(4..104).collect();
    let mut nodes = vec![
        with(
            Component::VFlex,
            None,
            &children,
            vec![ok(style("size_full"))],
        ),
        with(Component::List, None, &[2, 3], vec![dim("h", 150.)]),
    ];
    for _ in 0..102 {
        nodes.push(with(Component::Text, Some("row"), &[], vec![dim("h", 28.)]));
    }
    let (_view, cx) = draw(cx, nodes, 1, ListKind::Uniform, 2, ListSizes::Estimate(28.));
    assert_eq!(frame(cx, 1), (0., 0., SLOT_W, 150.));
    assert_eq!(frame(cx, 4).1, 150.);
    let last = "mod-node-103";
    assert!(cx.debug_bounds(last).is_none(), "a row out of sight");
    cx.simulate_event(ScrollEvent {
        position: point(px(SLOT_X + 50.), px(SLOT_Y + 400.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(-10_000.))),
        ..Default::default()
    });
    cx.run_until_parked();
    assert_eq!(frame(cx, 103), (0., SLOT_H - 28., SLOT_W, 28.));
    assert!(cx.debug_bounds("mod-node-1").is_none(), "the list is gone");
}
