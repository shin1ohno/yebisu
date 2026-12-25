//! Issue 2154: a view that nests very deep (a list in a list, 250 times) is
//! drawn with everything it says and does not use up the main thread's stack.
use super::{
    draw_tests::Host,
    fixtures::{Session, callback, dim, publication, with, with_list},
    *,
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, px, size};
use yebisu_mod_wire::{Component, ListKind, ListSizes, Node};

/// The deepest view the renderer accepts holds 256 nodes in one line.
const BOXES: usize = 250;

/// The left edge of the test region (`draw_tests`).
const LEFT: f32 = 100.;

/// `BOXES` boxes in each other, each `p` 1 inside the one around it; then the
/// `inner` nodes, which are the innermost box's.
fn nested(inner: Vec<Node>) -> Result<Scene> {
    let mut nodes = (1..BOXES)
        .map(|child| with(Component::VFlex, None, &[child], vec![dim("p", 1.)]))
        .collect::<Vec<_>>();
    let last = (BOXES..BOXES + inner.len()).collect::<Vec<_>>();
    nodes.push(with(Component::VFlex, None, &last, vec![dim("p", 1.)]));
    nodes.extend(inner);
    Session::new()?.adopt(publication(1, 1, nodes)?)
}

fn text(words: &str) -> Node {
    with(Component::Text, Some(words), &[], vec![dim("h", 20.)])
}

fn drawn(
    cx: &mut TestAppContext,
    scene: Result<Scene>,
) -> (gpui::Entity<Host>, &mut VisualTestContext) {
    let scene = scene.unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, _| {
        let mut state = ModViewState::default();
        state.install(Ok(scene));
        Host { state }
    });
    cx.simulate_resize(size(px(800.), px(800.)));
    cx.run_until_parked();
    (view, cx)
}

fn bounds(cx: &mut VisualTestContext, index: usize) -> gpui::Bounds<gpui::Pixels> {
    let id: &'static str = Box::leak(format!("mod-node-{index}").into_boxed_str());
    cx.debug_bounds(id).unwrap_or_else(|| panic!("no {id}"))
}

#[gpui::test]
fn issue_2154_a_very_deep_view_shows_its_text(cx: &mut TestAppContext) {
    let (_view, cx) = drawn(cx, nested(vec![text("x"), text("y")]));
    let (x, y) = (bounds(cx, BOXES), bounds(cx, BOXES + 1));
    for line in [x, y] {
        assert!(line.size.width > px(100.) && line.size.height == px(20.));
        // Each level drawn moves the text 1 pt in.
        assert!(
            line.left() <= px(LEFT + 48.),
            "{:?} levels are drawn in each other",
            line.left() - px(LEFT)
        );
    }
    assert_eq!(x.left(), y.left());
    assert!(y.top() >= x.bottom(), "in their order");
}

/// The event of a deep button still names the node the runner published.
#[gpui::test]
fn issue_2154_a_button_in_a_very_deep_view_takes_its_tap(cx: &mut TestAppContext) {
    let button = with(
        Component::Button,
        Some("Deep"),
        &[],
        vec![dim("w", 96.), dim("h", 44.), callback(tables::ON_CLICK, 7)],
    );
    let (view, cx) = drawn(cx, nested(vec![text("x"), button]));
    let at = bounds(cx, BOXES + 1).center();
    cx.simulate_click(at, Modifiers::default());
    let events = view.update(cx, |host, _| host.state.events.drain());
    assert_eq!(events.len(), 1);
    assert_eq!((events[0].target, events[0].callback), (BOXES + 1, 7));
}

/// Nothing changes in a view that fits, and a node with two parents, one near
/// the root and one far down, is drawn in both places.
#[test]
fn issue_2154_only_what_lies_too_deep_moves() {
    use super::depth::LEVELS;
    // `lists` are the children of each node, root first.
    let drawn = |lists: &[Vec<usize>]| {
        let nodes = lists
            .iter()
            .map(|children| with(Component::VFlex, None, children, vec![]))
            .collect();
        let scene = publication(1, 1, nodes)
            .and_then(|publish| Session::new()?.adopt(publish))
            .unwrap_or_else(|e| panic!("{e}"));
        let nodes = scene.nodes.into_iter();
        nodes.map(|node| node.children).collect::<Vec<_>>()
    };
    let line = |length: usize| {
        let mut lists = (1..length).map(|child| vec![child]).collect::<Vec<_>>();
        lists.push(Vec::new());
        lists
    };
    assert_eq!(drawn(&line(LEVELS)), line(LEVELS));

    // Two nodes too many. The last one, which has a child of its own, is also
    // in a second box of the root, two levels down.
    let last = LEVELS + 1;
    let (own, short) = (last + 1, last + 2);
    let mut lists = line(last + 1);
    lists[0] = vec![short, 1];
    lists[last].push(own);
    lists.extend([vec![], vec![last]]);
    let drawn = drawn(&lists);
    assert_eq!(drawn[0], [short, 1]);
    assert_eq!(drawn[short], [last, own]);
    assert_eq!(drawn[LEVELS - 1], [LEVELS, last, own]);
    assert!(drawn[LEVELS..short].iter().all(Vec::is_empty));
}

/// A list where the levels end shows its rows and what is in them, each as
/// high as it is: the heights the manifest fixed are those of other rows.
#[gpui::test]
fn issue_2154_a_list_at_the_last_level_shows_what_its_rows_hold(cx: &mut TestAppContext) {
    use super::depth::LEVELS;
    // Boxes down to the list, which has two rows of a box with a text in it.
    let list = LEVELS - 1;
    let mut nodes = (1..=list)
        .map(|child| with(Component::VFlex, None, &[child], vec![]))
        .collect::<Vec<_>>();
    nodes.push(with(
        Component::VirtualList,
        None,
        &[list + 1, list + 2],
        vec![],
    ));
    for text in [list + 3, list + 4] {
        nodes.push(with(Component::VFlex, None, &[text], vec![]));
    }
    nodes.extend([text("x"), text("y")]);
    let publish = publication(1, 1, nodes).and_then(|publish| {
        let heights = ListSizes::Sizes(vec![5., 5.]);
        with_list(publish, list, ListKind::Virtual, 2, heights)
    });
    let scene = publish.and_then(|publish| Session::new()?.adopt(publish));
    let (_view, cx) = drawn(cx, scene);
    let (x, y) = (bounds(cx, list + 3), bounds(cx, list + 4));
    assert_eq!((x.size.height, y.size.height), (px(20.), px(20.)));
    assert!(y.top() >= x.bottom(), "one below the other");
}
