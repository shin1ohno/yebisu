//! What a mod can show beside text and boxes: `YEBISU_MOD_FIXTURE=gallery`.
use super::{callback, dim, files, id, method, rgb, style, with};
use crate::mod_view::{Result, tables};
use yebisu_mod_wire as wire;
use yebisu_mod_wire::{Argument, Component, Counter, Op, StateStyle};

const GREY: u32 = 0x88_8888;

pub(super) fn nodes() -> Result<Vec<wire::Node>> {
    let text = |words: &str| with(Component::Text, Some(words), &[], vec![]);
    let quiet = vec![rgb("text_color", GREY)];
    let bright = vec![rgb("text_color", 0xFF_FFFF)];
    let pixelated = method(
        tables::IMAGE_RENDERING,
        vec![Argument::Text("pixelated".into())],
    );
    let mut icon_button = with(Component::Button, None, &[7], quiet);
    icon_button.ops.extend([
        dim("p", 12.),
        callback(tables::ON_CLICK, 30),
        method(tables::LABEL, vec![Argument::Text("Sort".into())]),
        state(StateStyle::Hover, 8),
    ]);
    let group = |name: &str| method(tables::GROUP, vec![Argument::Text(name.into())]);
    let mut stage = super::button("Stage", 80., 44., 31);
    stage.ops.extend([
        style("invisible")?,
        Op::Slot {
            name: tables::GROUP_HOVER.into(),
            node: 12,
        },
    ]);
    Ok(vec![
        with(
            Component::VFlex,
            None,
            &[1, 2, 3, 4, 5, 9, 13, 14],
            vec![style("size_full")?, dim("p", 12.), dim("gap", 8.)],
        ),
        text("Averaged when small"),
        files::picture(Component::Image, "grid", vec![dim("w", 72.)])?,
        text("Sharp when large"),
        files::picture(Component::Image, "pic", vec![dim("w", 60.), pixelated])?,
        with(Component::HFlex, None, &[6], vec![]),
        icon_button,
        files::picture(Component::Svg, "icon", vec![dim("size", 14.)])?,
        with(Component::Div, None, &[], bright),
        with(
            Component::HFlex,
            None,
            &[10, 11],
            vec![style("items_center")?, dim("gap", 8.), group("row")],
        ),
        text("Staged on hover"),
        stage,
        with(
            Component::Div,
            None,
            &[],
            vec![style("visible")?, group("row")],
        ),
        shape(0xA3_BE8C, &[(0., 0.), (40., 0.), (0., 40.)]),
        with(Component::Table, None, &[], vec![]),
    ])
}

fn state(name: StateStyle, node: usize) -> Op {
    Op::StateStyle { name, node }
}

/// A filled polygon.
pub(crate) fn shape(color: u32, points: &[(f64, f64)]) -> wire::Node {
    let mut ops = vec![rgb("bg", color)];
    ops.extend((0..).zip(points).map(|(at, &(x, y))| {
        let name = if at == 0 { "move_to" } else { "line_to" };
        method(name, vec![Argument::Number(x), Argument::Number(y)])
    }));
    ops.push(method("close", vec![]));
    with(Component::Path, None, &[], ops)
}

pub(super) fn finish(mut publish: wire::Publish) -> Result<wire::Publish> {
    publish.asset_manifests = ["grid", "pic", "icon"]
        .into_iter()
        .map(files::manifest)
        .collect::<Result<_>>()?;
    let root = with(
        Component::VFlex,
        None,
        &[1],
        vec![dim("w", 280.), dim("h", 180.), dim("p", 12.)],
    );
    let words = with(Component::Text, Some("Drag the corner"), &[], vec![]);
    overlay_window(publish, ("notes", "Notes", true), vec![root, words])
}

/// Opens a window over the terminal: its overlay and the view in it.
pub(crate) fn overlay_window(
    mut publish: wire::Publish,
    (name, title, resizable): (&str, &str, bool),
    mut nodes: Vec<wire::Node>,
) -> Result<wire::Publish> {
    if let Some(root) = nodes.first_mut() {
        root.ops.push(method(
            tables::OVERLAY_WINDOW,
            vec![
                Argument::Text(name.into()),
                Argument::Text(title.into()),
                Argument::Bool(resizable),
            ],
        ));
    }
    let view_ref = wire::EntityRef {
        id: Counter(500 + publish.views_full.len() as u64),
        incarnation: id(3)?,
        kind: wire::EntityKind::View,
    };
    // No view of a runner has another one's generation.
    let last = publish.views_full.iter().map(|view| view.generation.0);
    let generation = Counter(last.max().unwrap_or_default() + 1);
    publish.entities_full.push(wire::EntityCreate {
        r#ref: view_ref.clone(),
        rev: Counter(1),
        config: wire::EntityConfig::View {},
        state: wire::EntityState::View {
            parent: None,
            root: 0,
            generation,
            props_rev: Counter(1),
        },
        subscriptions: wire::Subscriptions {
            rev: Counter(1),
            events: Vec::new(),
        },
    });
    publish.views_full.push(wire::ViewSnapshot {
        view_ref,
        generation,
        root: 0,
        nodes,
        state_rev: publish.pub_rev,
    });
    publish
        .overlays_full
        .push(files::overlay(name, publish.pub_rev)?);
    Ok(publish)
}
