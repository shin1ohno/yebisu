//! Styles under the pointer, tints, labels, shapes and placeholders.
use super::draw_tests::{Host, bounds, host_scene};
use super::fixtures::{
    Session, callback, dim, method, picture, publication, rgb, shape, style, with,
};
use super::scene::{VISIBLE, over};
use super::*;
use crate::{shell::style::color, upstream::terminal_painter::ink::contrast};
use gpui::{
    Entity, Modifiers, MouseExitEvent, Role, TestAppContext, TouchEvent, TouchId, TouchPhase,
    VisualTestContext, point, px,
};
use yebisu_mod_wire::{Argument, Component, Node, Op, StateStyle};

fn adopt(nodes: Vec<Node>) -> Result<Scene> {
    Session::new()?.adopt(publication(1, 1, nodes)?)
}

fn number(name: &str, value: f64) -> Op {
    Op::ParamStyle {
        name: name.into(),
        args: vec![Argument::Number(value)],
    }
}

fn words(name: &str, text: &str) -> Op {
    method(name, vec![Argument::Text(text.into())])
}

fn tint(value: &str) -> Op {
    Op::ParamStyle {
        name: "bg".into(),
        args: vec![Argument::Text(value.into())],
    }
}

#[test]
fn issue_822_the_added_and_removed_lines_of_a_diff_are_seen() -> Result<()> {
    let line = |words: &str, ops| with(Component::Text, Some(words), &[], ops);
    let scene = adopt(vec![
        with(
            Component::VFlex,
            None,
            &[1, 2, 3, 4, 7, 8, 9],
            vec![rgb("bg", 0x10_1419)],
        ),
        line("let x = 1;", vec![]),
        line("+ let a = 1;", vec![tint("#a3be8c18")]),
        line("- let a = 0;", vec![tint("#bf616a18")]),
        // The mark in a text of its own, after the line's number.
        with(Component::HFlex, None, &[5, 6], vec![tint("#bf616a18")]),
        line("12 ", vec![rgb("text_color", 0x88_8888)]),
        line("- let b = 0;", vec![]),
        // Not a diff: a card, a grey line, a strong colour of the mod's own.
        line("let y = 2;", vec![tint("#a3be8c18")]),
        line("- one", vec![tint("#ffffff18")]),
        line("+ two", vec![tint("#a3be8cc0")]),
    ])?;
    let ground = 0x10_1419;
    let background = |index: usize| scene.nodes[index].style.background.unwrap_or_default();
    for index in [2, 3, 4] {
        let drawn = background(index);
        let seen = contrast(ground, over(ground, drawn));
        assert!(seen >= VISIBLE, "{index}: {seen}");
        assert!(seen < 1.45, "{index}: no more than is needed, {seen}");
        assert!(drawn & 0xff <= 0x80, "{index}: {drawn:#x}");
    }
    assert_eq!(background(2) >> 8, 0xa3_be8c, "the hue is the mod's");
    assert_eq!(
        [7, 8, 9].map(background),
        [0xa3be_8c18, 0xffff_ff18, 0xa3be_8cc0]
    );
    assert_eq!(scene.nodes[2].text.as_deref(), Some("+ let a = 1;"));
    assert_eq!(scene.nodes[3].text.as_deref(), Some("- let a = 0;"));
    Ok(())
}

fn grouped(name: &str) -> Op {
    words("group", name)
}

/// Two rows in group `row`, each with a button only the group's hover shows.
/// Rows are nodes 1 and 4, their buttons 2 and 5, the words in them 3 and 6.
fn rows() -> Result<Scene> {
    let row = |button: usize| -> Result<Node> {
        let ops = vec![style("w_full")?, dim("h", 44.), grouped("row")];
        Ok(with(Component::HFlex, None, &[button], ops))
    };
    let button = |label: usize, click: u64| -> Result<Node> {
        let shown = Op::Slot {
            name: "group_hover".into(),
            node: 7,
        };
        let ops = vec![
            dim("w", 80.),
            dim("h", 44.),
            callback("on_click", click),
            style("invisible")?,
            shown,
        ];
        Ok(with(Component::Button, None, &[label], ops))
    };
    let stage = || with(Component::Text, Some("Stage"), &[], vec![]);
    adopt(vec![
        with(Component::VFlex, None, &[1, 4], vec![style("size_full")?]),
        row(2)?,
        button(3, 71)?,
        stage(),
        row(5)?,
        button(6, 72)?,
        stage(),
        with(
            Component::Div,
            None,
            &[],
            vec![style("visible")?, grouped("row")],
        ),
    ])
}

/// Which of the two buttons are painted: a hidden box paints no child.
fn painted(cx: &mut VisualTestContext) -> (bool, bool) {
    (
        cx.debug_bounds("mod-node-3").is_some(),
        cx.debug_bounds("mod-node-6").is_some(),
    )
}

fn finger(cx: &mut VisualTestContext, at: gpui::Point<gpui::Pixels>) {
    for phase in [TouchPhase::Started, TouchPhase::Ended] {
        cx.simulate_event(TouchEvent {
            id: TouchId(5),
            phase,
            position: at,
            predicted_position: None,
            force: None,
        });
    }
    cx.run_until_parked();
}

fn clicks(view: &Entity<Host>, cx: &mut VisualTestContext) -> Vec<u64> {
    let events = view.update(cx, |host, _| host.state.events.drain());
    events.iter().map(|event| event.callback).collect()
}

#[gpui::test]
fn issue_598_a_rows_buttons_come_with_the_pointer_and_are_there_for_a_finger(
    cx: &mut TestAppContext,
) {
    let (view, cx) = host_scene(cx, rows().unwrap());
    assert_eq!(painted(cx), (true, true), "no pointer yet");
    let second = bounds(cx, 5).center();
    let first_row = bounds(cx, 1);
    cx.simulate_mouse_move(
        point(first_row.right() - px(4.), first_row.center().y),
        None,
        Modifiers::none(),
    );
    cx.run_until_parked();
    assert_eq!(painted(cx), (true, false), "the pointer is over row 1");
    cx.simulate_event(MouseExitEvent {
        position: point(px(0.), px(0.)),
        pressed_button: None,
        modifiers: Modifiers::none(),
    });
    cx.run_until_parked();
    assert_eq!(painted(cx), (true, true), "the pointer is gone");
    finger(cx, second);
    assert_eq!(clicks(&view, cx), [72]);
    assert_eq!(painted(cx), (true, true));
    // A finger instead of the pointer shows them as well.
    cx.simulate_mouse_move(first_row.center(), None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(painted(cx), (true, false));
    finger(cx, point(first_row.center().x, px(600.)));
    assert_eq!(painted(cx), (true, true));
    assert!(clicks(&view, cx).is_empty());
}

#[gpui::test]
fn issue_518_an_icon_brightens_with_the_button_around_it(cx: &mut TestAppContext) {
    let icon = picture(Component::Svg, "icon", vec![dim("size", 14.)]).unwrap();
    let hover = Op::StateStyle {
        name: StateStyle::Hover,
        node: 3,
    };
    let button = vec![rgb("text_color", 0x88_8888), dim("p", 8.), hover];
    let nodes = vec![
        with(Component::VFlex, None, &[1], vec![]),
        with(Component::Button, None, &[2], button),
        icon,
        with(
            Component::Div,
            None,
            &[],
            vec![rgb("text_color", 0xFF_FFFF)],
        ),
    ];
    let mut publish = publication(1, 1, nodes).unwrap();
    publish.asset_manifests = vec![fixtures::manifest("icon").unwrap()];
    let scene = Session::new().unwrap().adopt(publish).unwrap();
    let (view, cx) = host_scene(cx, scene);
    let inks = |view: &Entity<Host>, cx: &mut VisualTestContext| {
        let variants = view.update(cx, |host, _| host.state.pictures.variants(2));
        variants.iter().map(|it| it.ink).collect::<Vec<_>>()
    };
    assert_eq!(inks(&view, cx), [Some(0x8888_88FF)]);
    let at = bounds(cx, 1).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.run_until_parked();
    let hovered = inks(&view, cx);
    assert_eq!(hovered, [Some(0xFFFF_FFFF), Some(0x8888_88FF)]);
    cx.simulate_mouse_move(point(px(1.), px(700.)), None, Modifiers::none());
    cx.run_until_parked();
    assert_eq!(inks(&view, cx).first(), Some(&Some(0x8888_88FF)));
}

#[gpui::test]
fn issue_2056_a_mods_text_and_labels_are_spoken_in_order(cx: &mut TestAppContext) {
    let mut notes = with(Component::TextView, Some("## All **done**"), &[], vec![]);
    notes.text_format = Some(wire::TextFormat::Markdown);
    let scene = adopt(vec![
        with(
            Component::VFlex,
            None,
            &[1, 2, 3, 4],
            vec![words("accessibility_label", "Build status")],
        ),
        with(Component::Text, Some("3 tests failed"), &[], vec![]),
        with(Component::Button, Some("Retry"), &[], vec![]),
        notes,
        with(
            Component::Button,
            Some("X"),
            &[],
            vec![words("accessibility_label", "Close")],
        ),
    ])
    .unwrap();
    let spoken: Vec<_> = scene.nodes.iter().filter_map(SceneNode::spoken).collect();
    let expected = [
        (Role::Group, "Build status"),
        (Role::Label, "3 tests failed"),
        (Role::Button, "Retry"),
        (Role::Label, "All done"),
        (Role::Button, "Close"),
    ];
    assert_eq!(
        spoken,
        expected.map(|(role, words)| (role, words.to_owned()))
    );
    let (view, cx) = host_scene(cx, scene);
    assert!(view.update(cx, |host, _| host.state.error.is_none()));
    assert!(bounds(cx, 1).size.height > px(0.));
}

#[gpui::test]
fn issue_644_the_box_is_painted_nearly_opaque(cx: &mut TestAppContext) {
    let ops = vec![
        tint("#20202040"),
        dim("backdrop_blur", 8.),
        dim("size", 50.),
    ];
    let scene = adopt(vec![with(Component::Div, None, &[], ops)]).unwrap();
    let (_view, cx) = host_scene(cx, scene);
    let quads = cx.update(|window, _| window.painted_quads());
    let glass = gpui::rgba(0x2020_20E0).into();
    assert!(quads.iter().any(|quad| quad.background == glass));
}

#[test]
fn issue_644_a_box_that_asks_for_a_blur_hides_what_is_behind_it() -> Result<()> {
    let blurred = |ops: Vec<Op>| {
        adopt(vec![
            with(Component::Div, None, &[1], ops),
            with(Component::Text, Some("rows"), &[], vec![]),
        ])
    };
    let scene = blurred(vec![rgb("bg", 0x20_2020), dim("backdrop_blur", 8.)])?;
    let own = scene.nodes[0].style;
    assert_eq!((own.blur, own.background), (Some(8.), Some(0x2020_20FF)));
    assert_eq!(scene.nodes[1].text.as_deref(), Some("rows"));
    assert_eq!(draw::fill(&own), Some(0x2020_20FF));
    let glass = blurred(vec![tint("#20202040"), dim("backdrop_blur", 8.)])?;
    assert_eq!(draw::fill(&glass.nodes[0].style), Some(0x2020_20E0));
    let bare = blurred(vec![dim("backdrop_blur", 8.)])?;
    assert_eq!(
        draw::fill(&bare.nodes[0].style),
        Some((color::SURFACE << 8) | 0xE0)
    );
    let none = blurred(vec![tint("#20202040"), number("backdrop_blur", 0.)])?;
    assert_eq!(draw::fill(&none.nodes[0].style), Some(0x2020_2040));
    Ok(())
}

#[gpui::test]
fn issue_1492_a_thousand_shapes_side_by_side_are_one_drawn_element(cx: &mut TestAppContext) {
    let color = |at: usize| 0x10_0000 + at as u32;
    let mut nodes = vec![with(
        Component::VFlex,
        None,
        &(1..=1_001).collect::<Vec<_>>(),
        vec![dim("w", 300.), dim("h", 300.)],
    )];
    nodes.extend((0..1_000).map(|at| {
        let x = (at % 300) as f64;
        shape(color(at), &[(x, 0.), (x + 9., 0.), (x, 9.)])
    }));
    nodes.push(with(Component::Text, Some("torus"), &[], vec![]));
    let scene = adopt(nodes).unwrap();
    assert_eq!(
        scene.nodes.len(),
        1_003,
        "the wire's, and one that draws them"
    );
    for (at, node) in scene.nodes[1..=1_000].iter().enumerate() {
        let shape = node.look.shape.as_ref();
        let drawn = shape.map(|shape| (shape.color, shape.triangle().is_some()));
        assert_eq!(node.kind, Kind::Path);
        assert_eq!(drawn, Some((Some((color(at) << 8) | 0xFF), true)), "{at}");
    }
    assert_eq!(scene.nodes[0].children, [1_002, 1_001]);
    let order: Vec<usize> = (1..=1_000).collect();
    assert_eq!(scene.nodes[1_002].look.batch, order);
    // What it paints: every triangle, in order and in its own colour.
    let painted = draw::painted(1_002, &scene);
    let shown = |color: u32| u32::from(gpui::Rgba::from(gpui::Hsla::from(gpui::rgba(color))));
    let expected = (0..1_000).map(|at| {
        let x = (at % 300) as f32;
        let corners = [(x, 0.), (x + 9., 0.), (x, 9.)];
        (corners, shown((color(at) << 8) | 0xFF))
    });
    assert!(painted.into_iter().eq(expected));
    let (_view, cx) = host_scene(cx, scene);
    assert_eq!(bounds(cx, 1_002).size.height, px(0.), "it takes no room");
    assert_eq!(bounds(cx, 1_001).top(), bounds(cx, 0).top());
    assert!(cx.debug_bounds("mod-node-1").is_none(), "no element each");
}

#[gpui::test]
fn issue_1492_a_mesh_larger_than_the_reports_is_one_node(cx: &mut TestAppContext) {
    const COUNT: usize = 4_642;
    let mut corners = String::new();
    let mut colors = String::new();
    for at in 0..COUNT {
        let x = (at % 500) as f32 + 0.25;
        corners += &format!("{x} 0 {} 0.5 {x} -9 ", x + 9.);
        colors += &format!("{:06x} ", at + 1);
    }
    let mesh = |corners: &str, colors: &str| {
        let texts = [corners, colors].map(|text| Argument::Text(text.into()));
        let ops = vec![method("triangles", texts.to_vec())];
        adopt(vec![
            with(Component::VFlex, None, &[1], vec![]),
            with(Component::Path, None, &[], ops),
        ])
    };
    let of = |scene: &Scene| {
        let shape = scene.nodes[1].look.shape.as_ref();
        shape.map(|it| it.mesh.clone()).unwrap_or_default()
    };
    let scene = mesh(&corners, &colors).unwrap();
    let drawn = of(&scene);
    assert_eq!(drawn.len(), COUNT);
    let expected = (0..COUNT as u32).map(|at| ((at + 1) << 8) | 0xFF);
    assert!(drawn.iter().map(|it| it.color).eq(expected), "in order");
    assert_eq!(drawn[1].corners, [(1.25, 0.), (10.25, 0.5), (1.25, -9.)]);
    let painted = draw::painted(1, &scene).into_iter();
    let shown = |color: u32| u32::from(gpui::Rgba::from(gpui::Hsla::from(gpui::rgba(color))));
    let published = drawn.iter().map(|it| (it.corners, shown(it.color)));
    assert!(painted.eq(published), "all of it is painted");
    let (view, cx) = host_scene(cx, scene);
    assert!(view.update(cx, |host, _| host.state.error.is_none()));
    // Texts that do not belong together draw nothing.
    for (corners, colors) in [("0 0 1 1 2", "ff0000"), ("0 0 1 1 2 NaN", "ff0000")] {
        assert_eq!(of(&mesh(corners, colors).unwrap()), []);
    }
    assert_eq!(of(&mesh("0 0 1 1 2 2", "red").unwrap()), []);
}

#[test]
fn issue_1492_shapes_that_cannot_share_a_place_or_are_too_many() -> Result<()> {
    let square = [(0., 0.), (9., 0.), (9., 9.), (0., 9.)];
    let column = |gap: f64| {
        adopt(vec![
            with(Component::VFlex, None, &[1, 2], vec![number("gap", gap)]),
            shape(1, &square),
            shape(2, &square),
        ])
    };
    assert_eq!(column(0.)?.nodes[0].children, [3]);
    assert_eq!(column(4.)?.nodes[0].children, [1, 2], "the gap is theirs");

    // A command nobody can read: the shape is empty, not wrong.
    let mut broken = shape(1, &square);
    broken
        .ops
        .push(method("line_to", vec![Argument::Bool(true)]));
    let scene = adopt(vec![broken])?;
    let steps = scene.nodes[0].look.shape.as_ref().map(|it| it.steps.len());
    assert_eq!(steps, Some(0));

    // What one frame cannot turn into triangles is a placeholder.
    let mesh = method(
        "triangles",
        vec![
            Argument::Text("0 0 9 0 9 9 ".repeat(600)),
            Argument::Text("ff0000 ".repeat(600)),
        ],
    );
    let children: Vec<usize> = (1..=20).collect();
    let mut nodes = vec![with(Component::Div, None, &children, vec![])];
    nodes.extend((0..20).map(|_| with(Component::Path, None, &[], vec![mesh.clone()])));
    let scene = adopt(nodes)?;
    assert_eq!(scene.nodes[1].kind, Kind::Path);
    assert_eq!(scene.nodes[20].kind, Kind::Unknown(Component::Path));
    Ok(())
}
