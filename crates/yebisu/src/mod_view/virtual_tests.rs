//! Lists of many rows: only what shows is laid out, the runner's scroll
//! request is carried out exactly, and the offset is told.
use super::draw_tests::{Host, SLOT_H, SLOT_W, SLOT_X, SLOT_Y, bounds, frame, host_scene, ok};
use super::fixtures::{
    Session, callback, dim, manifest, picture, publication, style, with, with_list,
};
use super::*;
use gpui::{
    Entity, Modifiers, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, point, px,
};
use yebisu_mod_wire::{
    Component, Counter, EntityState, ListKind, ListSizes, Node, Point, Publish, ScrollRequest,
    SubscriptionEvent,
};

type Drawn<'a> = (Entity<Host>, &'a mut VisualTestContext);

/// `chain`, then a virtual list of rows this high, all of them sent.
fn virtual_list(rev: u64, chain: Vec<Node>, heights: &[f64]) -> Publish {
    let at = chain.len();
    let rows: Vec<usize> = (at + 1..=at + heights.len()).collect();
    let mut nodes = chain;
    nodes.push(with(Component::VirtualList, None, &rows, vec![]));
    nodes.extend(
        rows.iter()
            .map(|_| with(Component::Text, Some("row"), &[], vec![])),
    );
    let sizes = ListSizes::Sizes(heights.to_vec());
    let publish = ok(publication(rev, rev, nodes));
    ok(with_list(
        publish,
        at,
        ListKind::Virtual,
        heights.len(),
        sizes,
    ))
}

fn column() -> Node {
    with(Component::VFlex, None, &[1], vec![ok(style("size_full"))])
}

fn scroll_state(publish: &mut Publish, id: &str, row: usize) {
    for entity in &mut publish.entities_full {
        entity.subscriptions.events = vec![SubscriptionEvent::Scroll];
        if let EntityState::VirtualScroll { request, .. } = &mut entity.state {
            *request = Some(ScrollRequest {
                id: id.into(),
                index: row,
            });
        }
    }
}

fn follow(publish: &mut Publish) {
    for entity in &mut publish.entities_full {
        if matches!(entity.state, EntityState::VirtualScroll { .. }) {
            entity.subscriptions.events = vec![SubscriptionEvent::Scroll];
        }
    }
}

fn scroll(cx: &mut VisualTestContext, y: f32) {
    cx.simulate_event(ScrollEvent {
        position: point(px(SLOT_X + 10.), px(SLOT_Y + 60.)),
        delta: ScrollDelta::Pixels(point(px(0.), px(y))),
        ..Default::default()
    });
    cx.run_until_parked();
}

fn painted(cx: &mut VisualTestContext, index: usize) -> bool {
    let name: &'static str = Box::leak(format!("mod-node-{index}").into_boxed_str());
    cx.debug_bounds(name).is_some()
}

fn offsets(view: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<(usize, f32)> {
    let events = view.update(cx, |host, _| host.state.events.drain());
    let offset = |event: &ModEvent| match event.kind {
        EventKind::Scroll { y, .. } => Some((event.target, y)),
        _ => None,
    };
    events.iter().filter_map(offset).collect()
}

#[gpui::test]
fn issue_213_a_lazy_list_draws_the_rows_on_the_screen(cx: &mut TestAppContext) {
    let root = with(Component::Div, None, &[1], vec![dim("h", 200.)]);
    let publish = virtual_list(1, vec![root], &[28.; 50]);
    let (view, cx) = host_scene(cx, ok(ok(Session::new()).adopt(publish)));
    assert_eq!(view.read_with(cx, |host, _| host.state.error.clone()), None);
    assert_eq!(frame(cx, 1).3, 200.);
    // Rows 0 and 49 are nodes 2 and 51.
    assert_eq!(frame(cx, 2).1, 0.);
    assert!(!painted(cx, 51), "a row nobody sees was laid out");
    scroll(cx, -5_000.);
    assert!(painted(cx, 51));
    let last = bounds(cx, 51);
    assert_eq!(f32::from(last.top()) - SLOT_Y, 200. - 28.);
    assert!(!painted(cx, 2));
}

#[gpui::test]
fn issue_1148_the_asked_row_is_at_the_top(cx: &mut TestAppContext) {
    let heights: Vec<f64> = [40., 60., 80.].into_iter().cycle().take(200).collect();
    let publish = virtual_list(1, vec![column()], &heights);
    let mut session = ok(Session::new());
    let (view, cx) = host_scene(cx, ok(session.adopt(publish)));
    view.update(cx, |host, _| host.size = (SLOT_W, 480.));
    let end = 200. / 3. * 180. - 480.;
    assert!(end > 11_000.);
    let mut ask = |rev: u64, row: usize, cx: &mut VisualTestContext| {
        let mut publish = virtual_list(rev, vec![column()], &heights);
        scroll_state(&mut publish, &format!("request-{rev}"), row);
        let scene = ok(session.adopt(publish));
        view.update(cx, |host, cx| {
            host.state.install(Ok(scene));
            cx.notify();
        });
        cx.run_until_parked();
    };
    ask(2, 101, cx);
    // Row 101 is node 103.
    let top = frame(cx, 103).1;
    assert!(top.abs() < 0.5, "{top}");
    assert!(!painted(cx, 102), "row 100 shows above the asked one");
    assert_eq!(offsets(&view, cx), [(1, 6_040.)]);
    // The person scrolls on; the same request does not pull the list back.
    scroll(cx, -50.);
    assert_eq!(offsets(&view, cx), [(1, 6_090.)]);
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(frame(cx, 103).1, -50.);
    // From the end of the list it is the same place.
    scroll(cx, -50_000.);
    ask(3, 101, cx);
    assert!(frame(cx, 103).1.abs() < 0.5);
    ask(4, 199, cx);
    let last = frame(cx, 201);
    // It is 60 points high.
    assert!((last.1 + 60. - 480.).abs() < 0.5, "{last:?}");
}

#[gpui::test]
fn issue_828_the_runner_is_told_how_far_a_list_is_scrolled(cx: &mut TestAppContext) {
    let chain = vec![
        with(
            Component::VFlex,
            None,
            &[1, 2],
            vec![ok(style("size_full"))],
        ),
        with(Component::Text, Some("header"), &[], vec![dim("h", 24.)]),
    ];
    let mut publish = virtual_list(1, chain, &[20.; 100]);
    follow(&mut publish);
    let (view, cx) = host_scene(cx, ok(ok(Session::new()).adopt(publish)));
    view.update(cx, |host, cx| {
        host.size = (300., 400.);
        cx.notify();
    });
    cx.run_until_parked();
    assert_eq!(offsets(&view, cx), [], "an unmoved list was reported");
    scroll(cx, -20.);
    scroll(cx, -30.);
    // Rows 1 and 2 are nodes 4 and 5: row 2 starts 10 points above the list.
    assert!(!painted(cx, 4));
    assert_eq!(frame(cx, 5).1, 24. - 10.);
    let events = view.update(cx, |host, _| host.state.events.drain());
    assert_eq!(events.len(), 1, "{events:?}");
    assert_eq!(events[0].kind, EventKind::Scroll { x: 0., y: 50. });
    let action = ok(events[0].to_action(1, "e".into(), "l".into()));
    assert_eq!(action.kind, yebisu_mod_wire::ActionKind::Scroll);
    assert_eq!(
        (action.target, action.data.point),
        (2, Some(Point { x: 0., y: 50. }))
    );
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    assert_eq!(offsets(&view, cx), [], "a redraw was reported");
}

#[gpui::test]
fn issue_828_rows_of_unknown_height_take_the_height_they_have(cx: &mut TestAppContext) {
    // Estimated at 10 points, really 30.
    let rows: Vec<usize> = (2..102).collect();
    let mut nodes = vec![column(), with(Component::List, None, &rows, vec![])];
    nodes.extend(
        rows.iter()
            .map(|_| with(Component::Text, Some("row"), &[], vec![dim("h", 30.)])),
    );
    let publish = ok(publication(1, 1, nodes));
    let publish = ok(with_list(
        publish,
        1,
        ListKind::Measured,
        100,
        ListSizes::Estimate(10.),
    ));
    let (_, cx) = host_scene(cx, ok(ok(Session::new()).adopt(publish)));
    assert_eq!((frame(cx, 2).1, frame(cx, 3).1), (0., 30.));
    // The end is found in a few steps, and then nothing is under it.
    for _ in 0..12 {
        scroll(cx, -5_000.);
    }
    let last = frame(cx, 101);
    assert_eq!((last.1 + last.3, last.3), (SLOT_H, 30.));
    // Going up, rows that come in do not move the ones that show.
    for _ in 0..30 {
        let row = (2..102)
            .find(|&row| painted(cx, row) && frame(cx, row).1 >= 0.)
            .unwrap_or_else(|| panic!("no row"));
        let before = frame(cx, row).1;
        scroll(cx, 45.);
        assert_eq!(frame(cx, row).1, before + 45., "node {row}");
    }
}

#[gpui::test]
fn issue_1743_ten_thousand_rows_cost_only_what_shows(cx: &mut TestAppContext) {
    let nodes = |rows: usize| {
        let sent: Vec<usize> = (2..2 + rows).collect();
        let mut nodes = vec![column(), with(Component::VirtualList, None, &sent, vec![])];
        nodes.extend(
            sent.iter()
                .map(|_| with(Component::Text, Some("row"), &[], vec![])),
        );
        nodes
    };
    let list = |rows: usize| {
        let sizes = ListSizes::Sizes(vec![24.; rows]);
        let publish = ok(publication(1, 1, nodes(40)));
        ok(with_list(publish, 1, ListKind::Virtual, rows, sizes))
    };
    let (view, vcx) = host_scene(cx, ok(ok(Session::new()).adopt(list(10_000))));
    let content = view.read_with(vcx, |host, _| {
        let scene = host
            .state
            .scene
            .clone()
            .unwrap_or_else(|| panic!("no scene"));
        let list = scene.nodes[1]
            .list
            .clone()
            .unwrap_or_else(|| panic!("no list"));
        host.state.lists.view(&list).content(&list, 0.)
    });
    assert_eq!(content, 240_000.);
    assert!(painted(vcx, 2) && !painted(vcx, 40));
    // Deep in the rows that were not sent the list still says so.
    scroll(vcx, -100_000.);
    let said = vcx
        .debug_bounds("mod-list-unsent-1")
        .unwrap_or_else(|| panic!("blank rows say nothing"));
    // The words are 8 points inside their line.
    assert_eq!(f32::from(said.top()), SLOT_Y + 8.);
    // One row more is refused by the pinned wire; the notice names why.
    let refused = ok(Session::new()).adopt(list(10_001));
    let words = "a list has 10001 rows; 10000 is the most";
    assert_eq!(
        refused.map(|_| ()).map_err(|e| e.to_string()),
        Err(words.into())
    );
}

#[test]
fn issue_1743_a_longer_list_is_named_from_the_bytes_of_the_runner() {
    let mut session = ok(Session::new());
    let publish = virtual_list(1, vec![column()], &[24.; 2]);
    let bytes = ok(session.encode(publish));
    let text = String::from_utf8(bytes).unwrap_or_else(|e| panic!("{e}"));
    let longer = text.replace("\"item_count\":2", "\"item_count\":10001");
    assert_ne!(text, longer);
    let refused = session.adopt_bytes(longer.as_bytes());
    assert_eq!(refused, Err(Error::TooManyRows(10_001)));
}

#[test]
fn a_kept_list_starts_where_the_runner_has_it() {
    let mut publish = virtual_list(1, vec![column()], &[20.; 100]);
    for entity in &mut publish.entities_full {
        if let EntityState::VirtualScroll {
            offset,
            content_rev,
            ..
        } = &mut entity.state
        {
            *offset = Point { x: 0., y: 300. };
            *content_rev = Counter(2);
        }
    }
    let scene = ok(ok(Session::new()).adopt(publish));
    let list = scene.nodes[1]
        .list
        .clone()
        .unwrap_or_else(|| panic!("no list"));
    let lists = Lists::default();
    let fork = {
        assert_eq!(lists.view(&list).handle.offset().y, px(-300.));
        lists.fork()
    };
    lists.view(&list).handle.set_offset(point(px(0.), px(-10.)));
    assert_eq!(fork.view(&list).handle.offset().y, px(-300.));
}

/// A virtual list of 60 rows 40 points high, whose second row is `row`, node
/// 3 of the view, with the nodes `inside` it from node 62 on.
fn list_with(row: Node, inside: Vec<Node>) -> Publish {
    let rows: Vec<usize> = (2..62).collect();
    let mut nodes = vec![column(), with(Component::VirtualList, None, &rows, vec![])];
    let text = || with(Component::Text, Some("row"), &[], vec![]);
    nodes.extend((0..60).map(|_| text()));
    nodes[3] = row;
    nodes.extend(inside);
    let publish = ok(publication(1, 1, nodes));
    let sizes = ListSizes::Sizes(vec![40.; 60]);
    ok(with_list(publish, 1, ListKind::Virtual, 60, sizes))
}

#[gpui::test]
fn a_picture_in_a_row_is_drawn_and_comes_back_with_its_row(cx: &mut TestAppContext) {
    let row = with(Component::HFlex, None, &[62], vec![dim("h", 40.)]);
    let ops = vec![dim("w", 40.), dim("h", 40.)];
    let image = ok(picture(Component::Image, "grid", ops));
    let mut publish = list_with(row, vec![image]);
    publish.asset_manifests = vec![ok(manifest("grid"))];
    let (view, cx) = host_scene(cx, ok(ok(Session::new()).adopt(publish)));
    for _ in 0..3 {
        view.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
    }
    // Shrunk to its place: only drawing it makes a rendition.
    let made = |view: &Entity<Host>, cx: &mut VisualTestContext| {
        view.read_with(cx, |host, _| host.state.pictures.variants(62).len())
    };
    assert_eq!(frame(cx, 62), (0., 40., 40., 40.));
    assert_eq!(made(&view, cx), 1);
    scroll(cx, -1_000.);
    assert!(!painted(cx, 62));
    scroll(cx, 1_000.);
    assert!(painted(cx, 62));
    assert_eq!(made(&view, cx), 1);
}

#[gpui::test]
fn issue_5_a_row_tells_when_the_pointer_comes_and_goes(cx: &mut TestAppContext) {
    let ops = vec![dim("h", 40.), callback(tables::ON_HOVER, 9)];
    let row = with(Component::Text, Some("row"), &[], ops);
    let scene = ok(ok(Session::new()).adopt(list_with(row, vec![])));
    let (view, cx) = host_scene(cx, scene);
    let over = bounds(cx, 3).center();
    cx.simulate_mouse_move(over, None, Modifiers::none());
    cx.simulate_mouse_move(over + point(px(0.), px(200.)), None, Modifiers::none());
    cx.run_until_parked();
    let events = view.update(cx, |host, _| host.state.events.drain());
    let hovers: Vec<_> = events
        .iter()
        .map(|e| (e.target, e.callback, e.kind))
        .collect();
    let hover = |over| (3, 9, EventKind::Hover(over));
    assert_eq!(hovers, [hover(true), hover(false)]);
}

#[gpui::test]
fn issue_1984_a_placeholder_in_a_row_stands_for_all_in_it(cx: &mut TestAppContext) {
    let row = with(Component::Table, None, &[62], vec![]);
    let inside = with(Component::Text, Some("cell"), &[], vec![]);
    let scene = ok(ok(Session::new()).adopt(list_with(row, vec![inside])));
    let (_, cx) = host_scene(cx, scene);
    assert!(cx.debug_bounds("mod-unknown-3").is_some());
    assert!(!painted(cx, 62));
}

#[gpui::test]
fn a_row_draws_only_what_the_frame_has_left(cx: &mut TestAppContext) {
    // One text of nearly all the blocks a view may have. Drawn twice above
    // the list, it is all that a frame draws.
    let clipped = vec![dim("h", 10.), ok(style("overflow_hidden"))];
    for (above, spent) in [(vec![3], false), (vec![3, 3], true)] {
        let nodes = vec![
            with(
                Component::VFlex,
                None,
                &[1, 2],
                vec![ok(style("size_full"))],
            ),
            // Side by side, so that both are in sight.
            with(Component::HFlex, None, &above, clipped.clone()),
            with(Component::VirtualList, None, &[3], vec![]),
            Node {
                text_format: Some(yebisu_mod_wire::TextFormat::Markdown),
                ..with(
                    Component::TextView,
                    Some(&"- a\n".repeat(2_990)),
                    &[],
                    vec![],
                )
            },
        ];
        let publish = ok(publication(1, 1, nodes));
        let sizes = ListSizes::Sizes(vec![40.]);
        let publish = ok(with_list(publish, 2, ListKind::Virtual, 1, sizes));
        let (_, cx) = host_scene(cx, ok(ok(Session::new()).adopt(publish)));
        // Painted last: the text in the row.
        let row = frame(cx, 3);
        assert_eq!(row.1, 10.);
        assert_eq!(row.3 < 1_000., spent, "{row:?}");
    }
}

#[gpui::test]
fn issue_1148_a_row_far_down_is_at_the_top_too(cx: &mut TestAppContext) {
    // Heights that no float holds exactly add up to a drift over many rows.
    let heights = vec![61.3; 4_000];
    let mut publish = virtual_list(1, vec![column()], &heights);
    scroll_state(&mut publish, "far", 3_900);
    let (_, cx) = host_scene(cx, ok(ok(Session::new()).adopt(publish)));
    // Row 3900 is node 3902.
    let top = frame(cx, 3_902).1;
    assert!(top.abs() < 0.5, "{top}");
    scroll(cx, -50_000.);
    let last = frame(cx, 4_001);
    assert!((last.1 + 61.3 - SLOT_H).abs() < 0.5, "{last:?}");
}

#[gpui::test]
fn issue_1148_the_asked_row_of_unknown_height_is_at_the_top(cx: &mut TestAppContext) {
    // Estimated at 10 points, really 30.
    let rows: Vec<usize> = (2..102).collect();
    let list = |rev: u64| {
        let mut nodes = vec![column(), with(Component::List, None, &rows, vec![])];
        let row = || with(Component::Text, Some("row"), &[], vec![dim("h", 30.)]);
        nodes.extend(rows.iter().map(|_| row()));
        let publish = ok(publication(rev, rev, nodes));
        let sizes = ListSizes::Estimate(10.);
        ok(with_list(publish, 1, ListKind::Measured, 100, sizes))
    };
    let mut session = ok(Session::new());
    let (view, cx) = host_scene(cx, ok(session.adopt(list(1))));
    // Down to rows that are far below, then up by less than a screen.
    for (rev, row) in [(2, 60), (3, 55)] {
        let mut publish = list(rev);
        scroll_state(&mut publish, &format!("request-{rev}"), row);
        let scene = ok(session.adopt(publish));
        view.update(cx, |host, cx| {
            host.state.install(Ok(scene));
            cx.notify();
        });
        cx.run_until_parked();
        assert_eq!(frame(cx, row + 2).1, 0., "row {row}");
    }
}

#[test]
fn a_list_in_two_places_comes_to_rest() {
    // Each place has another width, so the rows never keep their heights.
    let rows: Vec<usize> = vec![2];
    let nodes = vec![
        column(),
        with(Component::List, None, &rows, vec![]),
        with(Component::Text, Some("row"), &[], vec![]),
    ];
    let publish = ok(publication(1, 1, nodes));
    let sizes = ListSizes::Estimate(10.);
    let publish = ok(with_list(publish, 1, ListKind::Measured, 1, sizes));
    let scene = ok(ok(Session::new()).adopt(publish));
    let list = scene.nodes[1]
        .list
        .clone()
        .unwrap_or_else(|| panic!("no list"));
    let view = Lists::default().view(&list);
    let mut frames = 0;
    while [(100., 40.), (300., 20.)]
        .into_iter()
        .fold(false, |asks, (width, height)| {
            let changed = view.measure(&list, 0, width, height) != 0.;
            view.unsettled(changed) || asks
        })
    {
        frames += 1;
        assert!(frames < 1_000, "the frame is drawn again for ever");
    }
    // A list that rested asks again.
    assert!(!view.unsettled(false));
    assert!(view.unsettled(true));
}
