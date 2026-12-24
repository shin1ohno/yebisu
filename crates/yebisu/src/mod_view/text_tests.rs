//! What a mod's text looks like: boxes that hug it, and many colours in one
//! element.
use super::draw_tests::{SLOT_W, SLOT_X, SLOT_Y, frame, host_nodes, ok};
use super::fixtures::{Session, callback, dim, publication, with};
use super::*;
use gpui::{ScrollDelta, ScrollEvent, TestAppContext, point, px};
use yebisu_mod_wire::{Argument, Component, Node, Op};

pub(super) fn method(name: &str, args: Vec<Argument>) -> Op {
    Op::Method {
        name: name.into(),
        args,
    }
}

pub(super) fn colour(name: &str, value: u32) -> Op {
    Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(f64::from(value))],
    }
}

pub(super) fn scene(nodes: Vec<Node>) -> Scene {
    ok(ok(Session::new()).adopt(ok(publication(1, 1, nodes))))
}

#[gpui::test]
fn issue_1612_a_box_with_a_maximum_height_hugs_one_line(cx: &mut TestAppContext) {
    for lines in [1usize, 50] {
        let children: Vec<usize> = (2..2 + lines).collect();
        let mut nodes = vec![
            with(Component::VFlex, None, &[1], vec![dim("h", 400.)]),
            with(
                Component::Div,
                None,
                &children,
                vec![dim("max_h", 300.), method("overflow_y_scrollbar", vec![])],
            ),
        ];
        nodes.extend(
            children
                .iter()
                .map(|_| with(Component::Text, Some("one line"), &[], vec![dim("h", 30.)])),
        );
        let (_view, cx) = host_nodes(cx, nodes);
        let height = if lines == 1 { 30. } else { 300. };
        assert_eq!(frame(cx, 1), (0., 0., SLOT_W, height), "{lines} lines");
        cx.simulate_event(ScrollEvent {
            position: point(px(SLOT_X + 10.), px(SLOT_Y + 10.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(-100.))),
            ..Default::default()
        });
        cx.run_until_parked();
        let first = if lines == 1 { 0. } else { -100. };
        assert_eq!(frame(cx, 2).1, first, "{lines} lines");
    }
}

/// The nodes a scene draws, each once per place it is drawn in.
fn drawn(scene: &Scene) -> Vec<usize> {
    let mut all = Vec::new();
    let mut pending = vec![scene.root];
    while let Some(index) = pending.pop() {
        all.push(index);
        let node = scene.node(index).unwrap_or_else(|| panic!("node {index}"));
        pending.extend(&node.children);
    }
    all
}

/// 100 lines of 30 coloured parts, and what line 1's fifth part also has.
fn diff(extra: Vec<Op>) -> Vec<Node> {
    const PARTS: usize = 30;
    let lines: Vec<usize> = (1..=100).collect();
    let mut nodes = vec![with(Component::VFlex, None, &lines, vec![])];
    for line in 0..lines.len() {
        let first = 101 + line * PARTS;
        let parts: Vec<usize> = (first..first + PARTS).collect();
        nodes.push(with(Component::HFlex, None, &parts, vec![]));
    }
    for line in 0..lines.len() {
        for part in 0..PARTS {
            let words = "é".repeat(part % 3 + 1);
            let mut ops = vec![colour("text_color", (line * 100 + part) as u32)];
            if (line, part) == (0, 4) {
                ops.extend(extra.clone());
            }
            nodes.push(with(Component::Text, Some(&words), &[], ops));
        }
    }
    nodes
}

#[gpui::test]
fn issue_727_a_line_of_thirty_colours_is_one_text(cx: &mut TestAppContext) {
    let plain = scene(diff(vec![]));
    assert_eq!(plain.nodes.len(), 3_101);
    assert!(drawn(&plain).len() <= 101, "{}", drawn(&plain).len());
    let line = &plain.nodes[1];
    assert_eq!(line.runs.len(), 30);
    let mut text = String::new();
    for (part, run) in line.runs.iter().enumerate() {
        let words = "é".repeat(part % 3 + 1);
        assert_eq!(run.len, words.len());
        assert_eq!(run.color, Some(((part as u32) << 8) | 0xFF));
        text.push_str(&words);
    }
    assert_eq!(line.text.as_deref(), Some(text.as_str()));

    // A part that takes taps stays a node of its own, under its own index.
    let tapped = scene(diff(vec![callback("on_click", 9)]));
    let children = &tapped.nodes[1].children;
    assert_eq!((children.len(), children[1]), (3, 105));
    assert_eq!(tapped.nodes[105].click, Some(9));
    assert_eq!(tapped.nodes[children[0]].runs.len(), 4);
    assert_eq!(tapped.nodes[children[2]].runs.len(), 25);
    let (_view, cx) = host_nodes(cx, diff(vec![callback("on_click", 9)]));
    let (before, own) = (frame(cx, children[0]), frame(cx, 105));
    assert!(before.2 > 0. && own.0 >= before.0 + before.2);
}

#[test]
fn issue_727_a_gap_or_a_box_keeps_the_texts_apart() {
    let row = |row: Vec<Op>, part: Vec<Op>| {
        let nodes = vec![
            with(Component::HFlex, None, &[1, 2], row),
            with(Component::Text, Some("a"), &[], part.clone()),
            with(Component::Text, Some("b"), &[], part),
        ];
        drawn(&scene(nodes)).len()
    };
    assert_eq!(row(vec![], vec![]), 1);
    assert_eq!(row(vec![dim("gap", 8.)], vec![]), 3);
    assert_eq!(row(vec![], vec![dim("w", 80.)]), 3);
}
