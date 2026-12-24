//! `Path` nodes: the drawing commands of `window.paint_path`, and the fill
//! colour as the node's `bg`. A mesh is thousands of them side by side, so
//! neighbours become one drawn element.
use super::{Kind, SceneNode, Style, style::hex};
use crate::mod_view::tables;
use yebisu_mod_wire as wire;

/// The commands of all shapes of one view; shapes over it are placeholders.
/// It is what the UI thread turns into triangles in one frame.
pub(super) const STEPS: usize = 40_000;
/// What a triangle of a mesh counts as.
const TRIANGLE: usize = 4;

/// A coordinate in points, or a part of the element's own size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Length {
    Points(f32),
    Part(f32),
}

impl Length {
    fn read(arg: &wire::Argument) -> Option<Self> {
        let limit = wire::limits::COORDINATE_ABS;
        match arg {
            wire::Argument::Number(v)
            | wire::Argument::Coordinate(v)
            | wire::Argument::Dimension(v)
                if v.is_finite() =>
            {
                Some(Self::Points(v.clamp(-limit, limit) as f32))
            }
            wire::Argument::Text(text) => {
                let percent: f32 = text.strip_suffix('%')?.parse().ok()?;
                let sane = percent.is_finite() && percent.abs() <= 10_000.;
                sane.then_some(Self::Part(percent / 100.))
            }
            _ => None,
        }
    }

    pub(crate) fn within(self, whole: f32) -> f32 {
        match self {
            Self::Points(points) => points,
            Self::Part(part) => part * whole,
        }
    }
}

pub(crate) type Spot = (Length, Length);

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Step {
    Move(Spot),
    Line(Spot),
    /// To, then the control point.
    Curve(Spot, Spot),
    Cubic(Spot, Spot, Spot),
    Arc {
        radii: Spot,
        rotation: f32,
        large: bool,
        sweep: bool,
        to: Spot,
    },
    Close,
}

/// One of a mesh: its corners in points and its colour as 0xRRGGBBAA.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Triangle {
    pub(crate) corners: [(f32, f32); 3],
    pub(crate) color: u32,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Shape {
    pub(crate) steps: Vec<Step>,
    /// Filled triangles, each in its own colour, painted in order before the
    /// steps. One node carries them all: as nodes of their own, 1,700 of them
    /// fill a publication.
    pub(crate) mesh: Vec<Triangle>,
    /// The line's width; without one the shape is filled.
    pub(crate) stroke: Option<f32>,
    /// 0xRRGGBBAA; the text colour around it without one.
    pub(crate) color: Option<u32>,
    /// A command could not be read: a wrong shape is not drawn at all.
    broken: bool,
}

impl Shape {
    /// Reads command `name`. Whether it is one.
    pub(super) fn method(&mut self, name: &str, args: &[wire::Argument]) -> bool {
        if name == tables::STROKE_WIDTH {
            self.stroke = match args {
                [width] => Length::read(width).map(|width| width.within(0.).clamp(0., 1_000.)),
                _ => None,
            };
            return true;
        }
        if name == tables::TRIANGLES {
            match triangles(args) {
                Some(triangles) => self.mesh.extend(triangles),
                None => self.broken = true,
            }
            return true;
        }
        if !tables::PATH_STEPS.contains(&name) {
            return false;
        }
        match step(name, args) {
            Some(step) => self.steps.push(step),
            None => self.broken = true,
        }
        true
    }

    /// The triangle this fills, for the short way to the screen.
    pub(crate) fn triangle(&self) -> Option<[Spot; 3]> {
        match (self.stroke, self.steps.as_slice()) {
            (
                None,
                [Step::Move(a), Step::Line(b), Step::Line(c)]
                | [Step::Move(a), Step::Line(b), Step::Line(c), Step::Close],
            ) => Some([*a, *b, *c]),
            _ => None,
        }
    }
}

fn step(name: &str, args: &[wire::Argument]) -> Option<Step> {
    let spot = |at: usize| {
        let (x, y) = (args.get(at)?, args.get(at + 1)?);
        Some((Length::read(x)?, Length::read(y)?))
    };
    let truthy = |at: usize| match args.get(at)? {
        wire::Argument::Bool(on) => Some(*on),
        wire::Argument::Number(v) => Some(*v != 0.),
        _ => None,
    };
    Some(match name {
        "move_to" => Step::Move(spot(0)?),
        "line_to" => Step::Line(spot(0)?),
        "curve_to" => Step::Curve(spot(0)?, spot(2)?),
        "cubic_bezier_to" => Step::Cubic(spot(0)?, spot(2)?, spot(4)?),
        "arc_to" => Step::Arc {
            radii: spot(0)?,
            rotation: Length::read(args.get(2)?)?.within(0.),
            large: truthy(3)?,
            sweep: truthy(4)?,
            to: spot(5)?,
        },
        "close" => Step::Close,
        _ => return None,
    })
}

/// A mesh as two texts: six numbers for each triangle, and its colour in hex
/// digits, with spaces between.
fn triangles(args: &[wire::Argument]) -> Option<Vec<Triangle>> {
    let [wire::Argument::Text(corners), wire::Argument::Text(colors)] = args else {
        return None;
    };
    let limit = wire::limits::COORDINATE_ABS as f32;
    let numbers = corners.split_whitespace().map(|number| {
        let number: f32 = number.parse().ok()?;
        number.is_finite().then(|| number.clamp(-limit, limit))
    });
    let numbers = numbers.collect::<Option<Vec<f32>>>()?;
    let (corners, rest) = numbers.as_chunks::<6>();
    let colors: Vec<&str> = colors.split_whitespace().collect();
    if !rest.is_empty() || colors.len() != corners.len() {
        return None;
    }
    let pairs = corners.iter().zip(colors);
    pairs
        .map(|(&[ax, ay, bx, by, cx, cy], color)| {
            Some(Triangle {
                corners: [(ax, ay), (bx, by), (cx, cy)],
                color: hex(color)?,
            })
        })
        .collect()
}

/// Takes the colour out of the box of a shape, and shapes over the limit out
/// of the view.
pub(super) fn finish(node: &mut SceneNode, left: &mut usize) {
    let Some(shape) = &mut node.look.shape else {
        return;
    };
    shape.color = node.style.background.take();
    if shape.broken {
        shape.steps.clear();
        shape.mesh.clear();
    }
    match left.checked_sub(shape.steps.len() + shape.mesh.len() * TRIANGLE) {
        Some(rest) => *left = rest,
        None => {
            node.look.shape = None;
            node.kind = Kind::Unknown(wire::Component::Path);
        }
    }
}

/// Makes one node of each group of neighbouring shapes that share a place.
/// The new node comes after the wire's, as `merge` does it.
pub(super) fn batches(nodes: &mut Vec<SceneNode>) {
    for index in 0..nodes.len() {
        let Some(parent) = nodes.get(index) else {
            return;
        };
        let gap = parent.style.gap > 0.;
        let alike = |a: usize, b: usize| {
            let (Some(a), Some(b)) = (nodes.get(a), nodes.get(b)) else {
                return false;
            };
            plain(a, gap) && plain(b, gap) && a.style == b.style
        };
        let groups: Vec<Vec<usize>> = parent
            .children
            .chunk_by(|&a, &b| alike(a, b))
            .map(<[usize]>::to_vec)
            .collect();
        if groups.iter().all(|group| group.len() < 2) {
            continue;
        }
        let mut kept = Vec::with_capacity(groups.len());
        for group in groups {
            let first = group.first().and_then(|&first| nodes.get(first)).cloned();
            match first {
                Some(mut first) if group.len() > 1 => {
                    first.look.shape = None;
                    first.look.batch = group;
                    kept.push(nodes.len());
                    nodes.push(first);
                }
                _ => kept.extend(group),
            }
        }
        if let Some(parent) = nodes.get_mut(index) {
            parent.children = kept;
        }
    }
}

/// Whether the node is a shape alone, and shares its place with the next one:
/// it takes no room, or lies over the others.
fn plain(node: &SceneNode, gap: bool) -> bool {
    let Style {
        width,
        height,
        padding,
        grow,
        fill,
        full_width,
        absolute,
        ..
    } = node.style;
    let roomless = width.is_none()
        && height.is_none()
        && padding == 0.
        && !(gap || grow || fill || full_width);
    node.kind == Kind::Path
        && node.look.shape.is_some()
        && node.look.label.is_none()
        && node.look.hover.is_none()
        && node.look.active.is_none()
        && node.look.group.is_none()
        && node.look.group_hover.is_none()
        && node.click.is_none()
        && node.key.is_none()
        && node.hover.is_none()
        && node.size.is_none()
        && node.layout.is_none()
        && node.entity.is_none()
        && node.children.is_empty()
        && (roomless || absolute)
}
