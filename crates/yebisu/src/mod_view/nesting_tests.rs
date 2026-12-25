//! Issue 2154: boxes that nest very deep (a list in a list, 250 times) are
//! drawn with everything they say and do not use up the main thread's stack.
//! Markdown and HTML have their own limit (`depth_tests.rs`).
use super::{
    draw_tests::{Host, SLOT_H, SLOT_W, SLOT_Y, bounds, host_scene},
    fixtures::{Session, callback, dim, publication, with, with_list},
    *,
};
use gpui::{Modifiers, TestAppContext, VisualTestContext, px};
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
    host_scene(cx, scene.unwrap_or_else(|e| panic!("{e}")))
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
    // The boxes that are not drawn in each other take no room either: each
    // has a padding, and all of them would push the text out of the region.
    assert!(
        x.top() <= px(SLOT_Y + 48.),
        "{:?} above the text",
        x.top() - px(SLOT_Y)
    );
}

/// A list in a list as Markdown makes it: a row of a bullet and a column that
/// holds the next list. Whatever is moved up is one below the other, not side
/// by side past the region's edge.
#[gpui::test]
fn issue_2154_a_very_deep_list_shows_every_line(cx: &mut TestAppContext) {
    // The levels are boxes of one child but for the last lists, each with a
    // bullet; whether a row or a column is the last box drawn, all is shown.
    for first in [Component::HFlex, Component::VFlex] {
        let second = match first {
            Component::HFlex => Component::VFlex,
            _ => Component::HFlex,
        };
        let mut nodes = Vec::new();
        let bullets = [BOXES, BOXES + 1, BOXES + 2, BOXES + 3];
        for level in 0..BOXES {
            let component = if level % 2 == 0 { first } else { second };
            let from_end = BOXES - 1 - level;
            let mut children = Vec::new();
            if component == Component::HFlex && from_end < 8 {
                children.push(bullets[3 - from_end / 2]);
            }
            if from_end > 0 {
                children.push(level + 1);
            } else {
                children.push(BOXES + 4);
            }
            nodes.push(with(component, None, &children, vec![]));
        }
        for words in ["one", "two", "three", "four", "the last line of the list"] {
            nodes.push(with(
                Component::Text,
                Some(words),
                &[],
                vec![dim("w", 100.), dim("h", 20.)],
            ));
        }
        let (_view, cx) = drawn(
            cx,
            publication(1, 1, nodes).and_then(|publish| Session::new()?.adopt(publish)),
        );
        let mut above = px(SLOT_Y);
        for line in BOXES..BOXES + 5 {
            let line = bounds(cx, line);
            assert!(line.top() >= above, "{first:?}: in their order");
            above = line.bottom();
            assert!(line.right() <= px(LEFT + SLOT_W), "{first:?}: {line:?}");
        }
        assert!(above <= px(SLOT_Y + SLOT_H), "{first:?}");
    }
}

/// A line that takes a tap as a whole is a box with a callback around its
/// text. It keeps the text, however deep it is, and its tap.
#[gpui::test]
fn issue_2154_a_very_deep_line_takes_its_tap(cx: &mut TestAppContext) {
    let line = with(
        Component::HFlex,
        None,
        &[BOXES + 1],
        vec![callback(tables::ON_CLICK, 9)],
    );
    let inner = with(Component::VFlex, None, &[BOXES + 2], vec![]);
    let mut nodes = (1..=BOXES)
        .map(|child| with(Component::VFlex, None, &[child], vec![]))
        .collect::<Vec<_>>();
    nodes.extend([line, inner, text("x")]);
    let scene = publication(1, 1, nodes).and_then(|publish| Session::new()?.adopt(publish));
    let (view, cx) = drawn(cx, scene);
    let at = bounds(cx, BOXES + 2).center();
    cx.simulate_click(at, Modifiers::default());
    let events = view.update(cx, |host, _| host.state.events.drain());
    assert_eq!(events.len(), 1, "the text is not in its line");
    assert_eq!((events[0].target, events[0].callback), (BOXES, 9));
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

    // Two nodes too many. The last one, a box around a child of its own, is
    // also in a second box of the root, two levels down. The boxes go.
    let last = LEVELS + 1;
    let (own, short) = (last + 1, last + 2);
    let mut lists = line(last + 1);
    lists[0] = vec![short, 1];
    lists[last].push(own);
    lists.extend([vec![], vec![last]]);
    let drawn = drawn(&lists);
    assert_eq!(drawn[0], [short, 1]);
    assert_eq!(drawn[short], [own]);
    assert_eq!(drawn[LEVELS - 1], [own]);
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

/// A hover card is drawn as its trigger, and a component yebisu cannot draw as
/// its name: where the levels end, and below, both show what they do elsewhere,
/// once.
#[gpui::test]
fn issue_2154_a_very_deep_card_shows_its_trigger(cx: &mut TestAppContext) {
    use super::depth::LEVELS;
    for boxes in [LEVELS - 2, LEVELS - 1, LEVELS + 20] {
        let mut nodes = (1..=boxes)
            .map(|child| with(Component::VFlex, None, &[child], vec![]))
            .collect::<Vec<_>>();
        let [card, trigger, line, unknown] = [boxes, boxes + 1, boxes + 2, boxes + 3];
        nodes.push(with(Component::HoverCard, None, &[trigger], vec![]));
        nodes.push(with(Component::HFlex, None, &[line, unknown], vec![]));
        nodes.push(text("x"));
        nodes.push(with(Component::Avatar, None, &[line], vec![]));
        let scene = publication(1, 1, nodes).and_then(|publish| Session::new()?.adopt(publish));
        let drawn_in = |index: usize| {
            let nodes = scene.iter().flat_map(|scene| &scene.nodes);
            // What the avatar holds is not drawn: its name stands for it.
            let nodes = nodes.filter(|node| !matches!(node.kind, Kind::Unknown(_)));
            nodes.filter(|node| node.children.contains(&index)).count()
        };
        assert_eq!((drawn_in(line), drawn_in(unknown)), (1, 1), "{boxes}");
        assert!(drawn_in(card) <= 1);
        let (_view, cx) = drawn(cx, scene);
        assert_eq!(bounds(cx, line).size.height, px(20.), "{boxes}");
        let shown: &'static str = Box::leak(format!("mod-unknown-{unknown}").into_boxed_str());
        let name = cx
            .debug_bounds(shown)
            .unwrap_or_else(|| panic!("no {shown}"));
        assert!(name.size.height > px(0.), "{boxes}: {name:?}");
    }
}
