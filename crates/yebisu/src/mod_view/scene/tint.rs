//! The rows of a diff. Mods tint added and removed lines with the theme's
//! colours at 9%, which nobody sees on a dark ground.
//!
//! Only a tint that says something is touched: a translucent colour, not a
//! grey, on a line whose text has a `+` or `-` in front. It keeps its hue and
//! takes more of it. Cards, hover washes and selections stay as published.
use super::{Kind, Scene, SceneNode};
use crate::{shell::style::color, upstream::terminal_painter::ink::contrast};

/// The least contrast between a tinted line and one without a tint.
pub(crate) const VISIBLE: f32 = 1.3;
/// A stronger tint than this is the mod's own strong colour.
const FAINT: u32 = 0x80;
/// The least distance of a colour's channels; below it is a grey.
const HUE: u32 = 0x18;
const STEP: usize = 4;
/// The texts looked at for the mark: a line number can come first.
const PIECES: usize = 3;

/// Raises the tints of all diff rows of the view. The receiver bounded how
/// often its nodes are drawn, so this walk is bounded too.
pub(super) fn diff_rows(scene: &mut Scene) {
    let mut open = vec![(scene.root, color::BACKGROUND)];
    while let Some((index, ground)) = open.pop() {
        let Some(node) = scene.nodes.get(index) else {
            continue;
        };
        let mut background = node.style.background;
        if let Some(tint) = background
            && marked(&scene.nodes, node)
        {
            background = Some(seen(tint, ground));
        }
        let under = background.map_or(ground, |tint| over(ground, tint));
        open.extend(node.children.iter().map(|&child| (child, under)));
        if let Some(node) = scene.nodes.get_mut(index) {
            node.style.background = background;
        }
    }
}

fn marked(nodes: &[SceneNode], node: &SceneNode) -> bool {
    let is_line = matches!(node.kind, Kind::Row | Kind::Div | Kind::Text);
    let children = node.children.iter().filter_map(|&child| nodes.get(child));
    let texts = children.filter_map(|child| child.text.as_deref());
    is_line
        && node
            .text
            .as_deref()
            .into_iter()
            .chain(texts)
            .take(PIECES)
            .any(|text| text.trim_start().starts_with(['+', '-', '−']))
}

/// `tint` with just enough of it to be seen on `ground`.
fn seen(tint: u32, ground: u32) -> u32 {
    let alpha = tint & 0xff;
    let channels = [tint >> 24, (tint >> 16) & 0xff, (tint >> 8) & 0xff];
    let most = channels.into_iter().max().unwrap_or_default();
    let least = channels.into_iter().min().unwrap_or_default();
    if alpha == 0 || alpha >= FAINT || most - least < HUE {
        return tint;
    }
    let with = |alpha: u32| (tint & !0xff) | alpha;
    (alpha..=FAINT)
        .step_by(STEP)
        .map(with)
        .find(|&tint| contrast(ground, over(ground, tint)) >= VISIBLE)
        .unwrap_or(with(FAINT))
}

/// `tint` (0xRRGGBBAA) over the opaque `ground` (0xRRGGBB).
pub(crate) fn over(ground: u32, tint: u32) -> u32 {
    let alpha = tint & 0xff;
    [16, 8, 0].into_iter().fold(0, |out, shift| {
        let under = (ground >> shift) & 0xff;
        let tinted = (tint >> (shift + 8)) & 0xff;
        out | ((tinted * alpha + under * (255 - alpha) + 127) / 255) << shift
    })
}
