//! A mod's text fields and the hover card around one: caret, zoom, wrapping
//! and size.
use super::draw_tests::{Host, SLOT_W, SLOT_X, SLOT_Y, frame, host_nodes, host_scene, ok};
use super::fixtures::{Session, dim, publication, style, with, with_field};
use super::text_tests::{colour, scene};
use super::*;
use crate::shell::{style::color, text_size};
use gpui::{
    Bounds, Entity, Modifiers, Pixels, ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext,
    point, px, rgb,
};
use yebisu_mod_wire::{Component, EntityConfig, Node, Op};

fn textarea(readonly: bool, wrap: bool) -> EntityConfig {
    EntityConfig::Textarea {
        placeholder: "Write a note".into(),
        masked: false,
        loading: false,
        readonly,
        rows: 1,
        min_height: 20.,
        max_height: 200.,
        wrap,
    }
}

fn input(masked: bool) -> EntityConfig {
    EntityConfig::Input {
        placeholder: "Name".into(),
        masked,
        loading: false,
        readonly: false,
        number: None,
    }
}

/// A column of fields, each with its text and operations.
fn fields(revision: u64, fields: Vec<(EntityConfig, &str, Vec<Op>)>) -> wire::Publish {
    let indices: Vec<usize> = (1..=fields.len()).collect();
    let mut nodes = vec![with(
        Component::VFlex,
        None,
        &indices,
        vec![ok(style("size_full"))],
    )];
    for (config, _, ops) in &fields {
        let component = match config {
            EntityConfig::Input { .. } => Component::Input,
            _ => Component::Textarea,
        };
        nodes.push(with(component, None, &[], ops.clone()));
    }
    let mut publish = ok(publication(revision, 1, nodes));
    for (index, (config, text, _)) in indices.into_iter().zip(fields) {
        publish = ok(with_field(publish, index, config, text));
    }
    publish
}

fn draw(cx: &mut TestAppContext, publish: wire::Publish) -> (Entity<Host>, &mut VisualTestContext) {
    host_scene(cx, ok(ok(Session::new()).adopt(publish)))
}

/// Where a quad 2 points wide in colour `color` is painted: a caret.
fn carets(cx: &mut VisualTestContext, color: u32) -> Vec<Bounds<f32>> {
    cx.update(|window, _| {
        let scale = window.scale_factor();
        let quads = window.painted_quads().into_iter();
        quads
            .filter(|quad| quad.background == rgb(color).into())
            .map(|quad| quad.bounds.map(|value| value.as_f32() / scale))
            .filter(|bounds| bounds.size.width == 2.)
            .collect()
    })
}

fn text(cx: &mut VisualTestContext) -> Bounds<Pixels> {
    cx.debug_bounds("mod-field-text")
        .unwrap_or_else(|| panic!("no field"))
}

fn luminance(color: u32) -> f64 {
    let channel = |shift: u32, weight: f64| {
        let value = f64::from((color >> shift) & 0xFF) / 255.;
        let linear = if value <= 0.040_45 {
            value / 12.92
        } else {
            ((value + 0.055) / 1.055).powf(2.4)
        };
        linear * weight
    };
    channel(16, 0.2126) + channel(8, 0.7152) + channel(0, 0.0722)
}

#[gpui::test]
fn issue_1714_the_caret_has_the_colour_of_the_fields_text(cx: &mut TestAppContext) {
    let (paper, ink) = (0xFD_E68A, 0x3D_2F00);
    let note = vec![colour("bg", paper), colour("text_color", ink)];
    let publish = fields(1, vec![(textarea(false, true), "note", note)]);
    let (view, cx) = draw(cx, publish);
    assert_eq!(view.update(cx, |host, _| host.state.error.clone()), None);
    assert!(carets(cx, ink).is_empty(), "a caret before the tap");
    let field = frame(cx, 1);
    let at = point(px(SLOT_X + 20.), px(SLOT_Y + field.1 + 10.));
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
    let shown = carets(cx, ink);
    assert_eq!(shown.len(), 1);
    // After the four characters, 7.8 points each, where the text ends.
    let end = f32::from(text(cx).left()) + 4. * 7.8;
    assert!((shown[0].origin.x - end).abs() < 1., "{shown:?} {end}");
    assert!(carets(cx, color::ACCENT).is_empty());
    let contrast = (luminance(paper) + 0.05) / (luminance(ink) + 0.05);
    assert!(contrast >= 3., "{contrast}");
}

#[gpui::test]
fn issue_1714_without_a_text_colour_the_caret_is_the_accent(cx: &mut TestAppContext) {
    let fields_of = || {
        fields(
            1,
            vec![
                (input(true), "häslich", vec![]),
                (textarea(true, true), "fixed", vec![]),
            ],
        )
    };
    let adopted = ok(ok(Session::new()).adopt(fields_of()));
    let shown = adopted.nodes[1].field.clone();
    let shown = shown.unwrap_or_else(|| panic!("no field"));
    assert_eq!((&*shown.text, shown.caret), ("•••••••", 21));
    let (view, cx) = draw(cx, fields_of());
    for (field, count) in [(1, 1), (2, 1)] {
        let (_, top, _, height) = frame(cx, field);
        assert!(height > 13., "{field}");
        let at = point(px(SLOT_X + 20.), px(SLOT_Y + top + 10.));
        cx.simulate_click(at, Modifiers::none());
        cx.run_until_parked();
        // A read-only field takes neither the caret nor the keys.
        assert_eq!(carets(cx, color::ACCENT).len(), count, "{field}");
        assert_eq!(view.update(cx, |host, _| host.state.focused), Some(1));
    }
}

#[gpui::test]
fn issue_1414_text_without_a_size_follows_the_zoom(cx: &mut TestAppContext) {
    // The wire has no Editor; a text area is its nearest component.
    let line = "0123456789".repeat(4);
    let mut widths = Vec::new();
    for factor in [1.0, 0.8] {
        text_size::set_factor(factor);
        for ops in [vec![], vec![dim("text_size", 13.)]] {
            let publish = fields(1, vec![(textarea(true, false), &line, ops)]);
            let (_view, cx) = draw(cx, publish);
            widths.push(f32::from(text(cx).size.width));
        }
    }
    text_size::set_factor(1.0);
    assert!((widths[0] - widths[1]).abs() <= 1., "{widths:?}");
    assert!((widths[2] - widths[3]).abs() <= 1., "{widths:?}");
    assert!(widths[2] < widths[0] * 0.9, "{widths:?}");
}

#[gpui::test]
fn issue_763_a_preview_wraps_or_scrolls_and_keeps_its_place(cx: &mut TestAppContext) {
    let long = "abcdefghi ".repeat(20);
    let source = format!("{long}{}", "\nline".repeat(30));
    for source in [long.as_str(), source.as_str()] {
        let next = |revision, wrap| {
            let publish = fields(revision, vec![(textarea(true, wrap), source, vec![])]);
            ok(ok(Session::new()).adopt(publish))
        };
        let (view, cx) = host_scene(cx, next(1, false));
        view.update(cx, |host, cx| {
            host.size = (300., 600.);
            cx.notify();
        });
        cx.run_until_parked();
        let one_line = source == long;
        let line = 13. * 1.5;
        let unwrapped = text(cx);
        assert!(unwrapped.size.width > px(200. * 7.8));
        if one_line {
            assert!(unwrapped.size.height < px(line * 1.5));
        }
        let scroll = |cx: &mut VisualTestContext, x: f32, y: f32| {
            let before = text(cx).origin;
            cx.simulate_event(ScrollEvent {
                position: point(px(SLOT_X + 20.), px(SLOT_Y + 12.)),
                delta: ScrollDelta::Pixels(point(px(x), px(y))),
                ..Default::default()
            });
            cx.run_until_parked();
            let after = text(cx).origin;
            (f32::from(after.x - before.x), f32::from(after.y - before.y))
        };
        assert_eq!(scroll(cx, -100., 0.), (-100., 0.));
        let down = if one_line { 0. } else { -60. };
        assert_eq!(scroll(cx, 0., -60.), (0., down));
        let top = text(cx).top();
        view.update(cx, |host, cx| {
            host.state.install(Ok(next(2, true)));
            cx.notify();
        });
        cx.run_until_parked();
        let wrapped = text(cx);
        assert!(wrapped.size.width <= px(300.), "{wrapped:?}");
        assert!(wrapped.size.height > unwrapped.size.height + px(line * 3.));
        assert_eq!(wrapped.top(), top, "the place in the text moved");
        assert!(wrapped.left() > px(SLOT_X), "still scrolled sideways");
        assert_eq!(scroll(cx, -100., 0.).0, 0.);
        let shown = view.update(cx, |host, _| {
            let scene = host.state.scene.clone()?;
            Some(scene.node(1)?.field.as_ref()?.text.to_string())
        });
        assert_eq!(shown.as_deref(), Some(source));
    }
}

#[gpui::test]
fn issue_2016_a_hover_cards_trigger_keeps_its_width(cx: &mut TestAppContext) {
    let row =
        |children: &[usize]| with(Component::HFlex, None, children, vec![ok(style("w_full"))]);
    let square = || {
        with(
            Component::Div,
            None,
            &[],
            vec![dim("w", 40.), dim("h", 40.)],
        )
    };
    let field = || with(Component::Div, None, &[9], vec![ok(style("flex_1"))]);
    let slot = |name: &str, node| Op::Slot {
        name: name.into(),
        node,
    };
    let nodes: Vec<Node> = vec![
        with(Component::VFlex, None, &[1, 4], vec![]),
        row(&[2, 3]),
        field(),
        square(),
        row(&[5, 7]),
        with(
            Component::HoverCard,
            None,
            &[],
            vec![slot("trigger", 6), slot("content", 8)],
        ),
        field(),
        square(),
        with(Component::Text, Some("more"), &[], vec![]),
        with(Component::Text, Some("name"), &[], vec![]),
    ];
    assert_eq!(scene(nodes.clone()).nodes[5].trigger, Some(6));
    let (_view, cx) = host_nodes(cx, nodes);
    let (a, b) = (frame(cx, 2), frame(cx, 6));
    assert_eq!((a.0, a.2, b.0, b.2), (0., SLOT_W - 40., 0., SLOT_W - 40.));
    assert_eq!((frame(cx, 3).0, frame(cx, 7).0), (280., 280.));
    // The card is not drawn in the row.
    assert!(cx.debug_bounds("mod-node-8").is_none());
}
