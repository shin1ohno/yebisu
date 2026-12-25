//! What the runner is told of besides taps and keys, and that the node with
//! the keys keeps them over a new publication.
use super::draw_tests::{Host, bounds, host_scene, ok};
use super::events::EVENT_CAPACITY;
use super::fixtures::{Session, callback, dim, method, publication, style, with, with_field};
use super::*;
use gpui::{Entity, Modifiers, TestAppContext, VisualTestContext, point, px};
use yebisu_mod_wire::{Argument, Component, EntityConfig, Node, Op};

fn adopt(nodes: Vec<Node>) -> Scene {
    ok(ok(Session::new()).adopt(ok(publication(1, 1, nodes))))
}

fn drain(view: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<ModEvent> {
    view.update(cx, |host, _| host.state.events.drain())
}

fn redraw(view: &Entity<Host>, cx: &mut VisualTestContext) {
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
}

#[gpui::test]
fn issue_5_a_button_tells_when_the_pointer_comes_and_goes(cx: &mut TestAppContext) {
    let button = vec![
        dim("w", 96.),
        dim("h", 44.),
        callback(tables::ON_CLICK, 7),
        callback(tables::ON_HOVER, 9),
    ];
    let scene = adopt(vec![
        with(Component::VFlex, None, &[1], vec![ok(style("size_full"))]),
        with(Component::Button, Some("Go"), &[], button),
    ]);
    let (view, cx) = host_scene(cx, scene);
    let over = bounds(cx, 1).center();
    cx.simulate_mouse_move(over, None, Modifiers::none());
    redraw(&view, cx);
    cx.simulate_mouse_move(over + point(px(2.), px(2.)), None, Modifiers::none());
    cx.simulate_mouse_move(point(px(5.), px(5.)), None, Modifiers::none());
    cx.run_until_parked();
    let events = drain(&view, cx);
    let hovers: Vec<_> = events
        .iter()
        .map(|e| (e.target, e.callback, e.kind))
        .collect();
    assert_eq!(
        hovers,
        [
            (1, 9, EventKind::Hover(true)),
            (1, 9, EventKind::Hover(false))
        ]
    );
}

#[gpui::test]
fn issue_597_a_mod_learns_whether_its_text_is_cut(cx: &mut TestAppContext) {
    let text = |words: &str| {
        let clamp = Op::ParamStyle {
            name: "line_clamp".into(),
            args: vec![Argument::Number(3.)],
        };
        let ops = vec![
            ok(style("w_full")),
            clamp,
            callback(tables::ON_TEXT_LAYOUT, 4),
        ];
        with(Component::Text, Some(words), &[], ops)
    };
    let scene = adopt(vec![
        with(
            Component::VFlex,
            None,
            &[1, 2],
            vec![ok(style("size_full"))],
        ),
        text(&"message ".repeat(75)),
        text("ten chars."),
    ]);
    let (view, cx) = host_scene(cx, scene);
    let mut before = usize::MAX;
    for width in [320., 640.] {
        view.update(cx, |host, _| host.size.0 = width);
        redraw(&view, cx);
        let layouts: Vec<_> = drain(&view, cx)
            .iter()
            .map(|event| match event.kind {
                EventKind::Layout(layout) => (event.target, layout),
                other => panic!("{other:?}"),
            })
            .collect();
        let [(1, long), (2, short)] = layouts.as_slice() else {
            panic!("{layouts:?}");
        };
        assert_eq!((long.width, long.overflow), (width, true));
        assert!(
            long.lines > 3 && long.lines < before,
            "{long:?} after {before}"
        );
        before = long.lines;
        assert_eq!(
            (short.width, short.lines, short.overflow),
            (width, 1, false)
        );
        // The lines this iPad draws are as high as the report says.
        let drawn = f32::from(bounds(cx, 1).size.height);
        assert!(
            (drawn / 3. * long.lines as f32 - long.height).abs() < 1.,
            "{long:?} {drawn}"
        );
        redraw(&view, cx);
        assert_eq!(drain(&view, cx), []);
    }
}

fn origin(tab: &str, pane: &str) -> Origin {
    Origin {
        space: Some("s1".into()),
        tab: Some(tab.into()),
        pane: Some(pane.into()),
    }
}

#[test]
fn issue_1652_a_tap_carries_the_terminal_the_person_was_on() {
    let mut state = ModViewState::default();
    state.install(Fixture::Counter.adopt());
    state.seen_from(origin("t1", "p1"));
    state.seen_from(origin("t2", "p2"));
    assert!(state.hit(Hit::Tap(3)));
    state.seen_from(origin("t1", "p1"));
    let events = state.events.drain();
    assert_eq!(events[0].origin.as_deref(), Some(&origin("t2", "p2")));
}

#[test]
fn a_state_takes_the_place_of_the_queued_one_and_taps_stay_in_order() {
    let mut state = ModViewState::default();
    let scene = adopt(vec![with(
        Component::Div,
        None,
        &[],
        vec![
            callback(tables::ON_SIZE_CHANGE, 1),
            callback(tables::ON_CLICK, 2),
        ],
    )]);
    state.install(Ok(scene));
    state.hit(Hit::Size(0, 10., 10.));
    assert!(state.hit(Hit::Tap(0)));
    state.hit(Hit::Size(0, 20., 10.));
    state.hit(Hit::Size(0, 20.2, 10.));
    let kinds: Vec<_> = state.events.drain().iter().map(|e| e.kind).collect();
    let size = EventKind::Size {
        width: 20.,
        height: 10.,
    };
    assert_eq!(kinds, [EventKind::Click, size]);
    // A full queue does not swallow the last state: it is told later.
    for _ in 0..EVENT_CAPACITY {
        state.hit(Hit::Tap(0));
    }
    state.hit(Hit::Size(0, 30., 10.));
    assert_eq!(state.events.len(), EVENT_CAPACITY);
    state.events.drain();
    state.hit(Hit::Size(0, 30., 10.));
    assert_eq!(state.events.len(), 1);
}

#[test]
fn what_the_wire_has_no_action_for_is_an_error() {
    let mut state = ModViewState::default();
    state.install(Fixture::Counter.adopt());
    state.show(false);
    assert!(state.command("open chat"));
    let events = state.events.drain();
    assert_eq!(events[1].key.as_deref(), Some("open chat"));
    let refused = |event: &ModEvent| event.to_action(1, "e".into(), "l".into()).map(|_| ());
    assert_eq!(refused(&events[0]), Err(Error::NoAction("visibility")));
    assert_eq!(refused(&events[1]), Err(Error::NoAction("command")));
}

/// A column of `labels`, then a box that takes keys, in generation `rev`.
fn form(session: &mut Session, rev: u64, labels: &[&str]) -> Scene {
    let field = labels.len() + 1;
    let children: Vec<usize> = (1..=field).collect();
    let mut nodes = vec![with(Component::VFlex, None, &children, vec![])];
    nodes.extend(
        labels
            .iter()
            .map(|label| with(Component::Text, Some(label), &[], vec![])),
    );
    let ops = vec![callback(tables::ON_KEY_DOWN, 12)];
    nodes.push(with(Component::Div, None, &[], ops));
    ok(session.adopt(ok(publication(rev, rev, nodes))))
}

#[test]
fn issue_1464_the_same_box_keeps_the_keys_over_a_new_publication() {
    let mut session = ok(Session::new());
    let mut state = ModViewState::default();
    state.install(Ok(form(&mut session, 1, &["Count 1"])));
    state.hit(Hit::Tap(2));
    // Each key makes the mod publish again.
    for rev in 2..5 {
        assert!(
            state.hit(Hit::Key("a".into())),
            "keys were lost before {rev}"
        );
        state.install(Ok(form(&mut session, rev, &[&format!("Count {rev}")])));
    }
    // With a line more above it nothing says that it is the same box.
    // Another box stands at its index, and must not get what is typed.
    let fields = |rev: u64, boxes: usize| {
        let children: Vec<usize> = (1..=boxes).collect();
        let mut nodes = vec![with(Component::VFlex, None, &children, vec![])];
        let ops = || vec![callback(tables::ON_KEY_DOWN, 12)];
        nodes.extend((0..boxes).map(|_| with(Component::Div, None, &[], ops())));
        ok(publication(rev, rev, nodes))
    };
    state.install(session.adopt(fields(5, 2)));
    state.hit(Hit::Tap(2));
    assert_eq!(state.focused, Some(2));
    state.install(session.adopt(fields(6, 3)));
    assert_eq!((state.error.clone(), state.focused), (None, None));
}

#[test]
fn issue_1464_an_input_keeps_the_keys_wherever_it_moves() {
    let mut session = ok(Session::new());
    let config = EntityConfig::Input {
        placeholder: String::new(),
        masked: false,
        loading: false,
        readonly: false,
        number: None,
    };
    let mut state = ModViewState::default();
    for (rev, at) in [(1, 1), (2, 3)] {
        let children: Vec<usize> = (1..=at).collect();
        let mut nodes = vec![with(Component::VFlex, None, &children, vec![])];
        nodes.extend((1..at).map(|_| with(Component::Text, Some("above"), &[], vec![])));
        nodes.push(with(Component::Input, None, &[], vec![]));
        let publish = ok(publication(rev, rev, nodes));
        let publish = ok(with_field(publish, at, config.clone(), "x"));
        state.install(session.adopt(publish));
        assert_eq!(state.error, None);
        if rev == 1 {
            state.hit(Hit::Tap(at));
        }
        assert_eq!(state.focused, Some(at));
    }
}

#[test]
fn a_new_publication_tells_the_size_of_a_new_node_only() {
    let mut session = ok(Session::new());
    let mut state = ModViewState::default();
    let mut publish = |rev: u64, kind: Component| {
        let ops = vec![
            callback(tables::ON_SIZE_CHANGE, rev),
            method("overflow_y_scrollbar", vec![]),
        ];
        let nodes = vec![
            with(Component::Div, None, &[1], vec![]),
            with(kind, None, &[], ops),
        ];
        state.install(session.adopt(ok(publication(rev, rev, nodes))));
        state.hit(Hit::Size(1, 50., 50.));
        state.events.drain().len()
    };
    // Otherwise a mod that publishes for each size never comes to rest.
    assert_eq!(publish(1, Component::Div), 1);
    assert_eq!(publish(2, Component::Div), 0);
    assert_eq!(publish(3, Component::VFlex), 1);
}

#[test]
fn a_shape_that_is_reported_stays_a_node_of_its_own() {
    let shape = |ops: Vec<Op>| {
        let mut all = vec![
            method("move_to", vec![Argument::Number(0.), Argument::Number(0.)]),
            method("line_to", vec![Argument::Number(9.), Argument::Number(9.)]),
        ];
        all.extend(ops);
        with(Component::Path, None, &[], all)
    };
    for (name, count) in [
        (None, 1),
        (Some(tables::ON_HOVER), 3),
        (Some(tables::ON_SIZE_CHANGE), 3),
        (Some(tables::ON_TEXT_LAYOUT), 3),
    ] {
        let reported = name.map(|name| callback(name, 4));
        let scene = adopt(vec![
            with(Component::Div, None, &[1, 2, 3], vec![]),
            shape(vec![]),
            shape(reported.into_iter().collect()),
            shape(vec![]),
        ]);
        assert_eq!(scene.nodes[0].children.len(), count, "{name:?}");
    }
}
