//! `Path` nodes: the drawing commands of `window.paint_path`, and the fill
//! colour as the node's `bg`. A mesh is thousands of them side by side, so
//! neighbours become one drawn element.
use super::{Kind, SceneNode, Style, style::hex};
use crate::mod_view::tables;
use yebisu_mod_wire as wire;

/// The commands of all shapes of one view, each place a shape is drawn in
/// counted; shapes over it are placeholders. It is what the UI thread puts on
/// the screen in one frame.
const STEPS: usize = 40_000;
/// What a triangle of a mesh counts as.
const TRIANGLE: usize = 4;
/// What the UI thread fills itself in one frame, as the sum of the squares of
/// the shapes' lines: each line can cross all others. It is a fill of 400
/// lines, or 100 of 40. A larger one is made into triangles here.
const FILLS: usize = 160_000;
/// The lines a curve counts as, and one whose points are far apart.
const CURVE: usize = 4;
const LONG_CURVE: usize = 512;
/// A curve inside this many points is a short one.
const SHORT: f32 = 4_096.;

/// What the shapes of one view may still take.
pub(super) struct Limits {
    steps: usize,
    fills: usize,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            steps: STEPS,
            fills: FILLS,
        }
    }
}

/// In how many places each node of `view` is drawn. The receiver bounded
/// their sum.
pub(super) fn places(view: &wire::ViewSnapshot) -> Vec<usize> {
    let mut places = vec![0_usize; view.nodes.len()];
    let mut open = vec![view.root];
    while let Some(index) = open.pop() {
        if let (Some(count), Some(node)) = (places.get_mut(index), view.nodes.get(index)) {
            *count += 1;
            open.extend(&node.children);
            open.extend(node.ops.iter().filter_map(|op| match op {
                wire::Op::Slot { node, .. } => Some(*node),
                _ => None,
            }));
        }
    }
    places
}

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

fn is_far(spot: &Spot) -> bool {
    [spot.0, spot.1].iter().any(|length| match length {
        Length::Points(points) => points.abs() > SHORT,
        Length::Part(part) => part.abs() > 1.,
    })
}

fn has_part(spot: &Spot) -> bool {
    matches!(spot.0, Length::Part(_)) || matches!(spot.1, Length::Part(_))
}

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

impl Step {
    fn spots(&self) -> Vec<Spot> {
        match *self {
            Self::Move(to) | Self::Line(to) => vec![to],
            Self::Curve(to, control) => vec![to, control],
            Self::Cubic(to, a, b) => vec![to, a, b],
            Self::Arc { radii, to, .. } => vec![radii, to],
            Self::Close => Vec::new(),
        }
    }

    /// About how many lines it is drawn as.
    fn lines(&self) -> usize {
        match self {
            Self::Move(_) | Self::Line(_) | Self::Close => 1,
            _ if self.spots().iter().any(is_far) => LONG_CURVE,
            _ => CURVE,
        }
    }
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
    /// The steps of a large fill as triangles; `steps` is then empty.
    pub(crate) solid: Vec<[(f32, f32); 3]>,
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

/// Takes the colour out of the box of a shape drawn in `places` places, and
/// shapes over the limit out of the view.
pub(super) fn finish(node: &mut SceneNode, places: usize, left: &mut Limits) {
    let Some(shape) = &mut node.look.shape else {
        return;
    };
    shape.color = node.style.background.take();
    if shape.broken {
        shape.steps.clear();
        shape.mesh.clear();
    }
    match cost(shape, places, left) {
        Some(rest) => left.steps = rest,
        None => {
            node.look.shape = None;
            node.kind = Kind::Unknown(wire::Component::Path);
        }
    }
}

/// The steps left after `shape`, or `None` when it is too much.
fn cost(shape: &mut Shape, places: usize, left: &mut Limits) -> Option<usize> {
    let lines: usize = shape.steps.iter().map(Step::lines).sum();
    let own = lines + shape.mesh.len() * TRIANGLE;
    let rest = left.steps.checked_sub(own.saturating_mul(places))?;
    if shape.stroke.is_some() || shape.triangle().is_some() {
        return Some(rest);
    }
    let crossings = lines.saturating_mul(lines).saturating_mul(places);
    if let Some(fills) = left.fills.checked_sub(crossings) {
        left.fills = fills;
        return Some(rest);
    }
    // A part of the element's size is known only when it is drawn.
    if shape
        .steps
        .iter()
        .flat_map(Step::spots)
        .any(|spot| has_part(&spot))
    {
        return None;
    }
    // One nobody can fill takes its steps all the same.
    left.steps = rest;
    let filled = super::super::draw::path(shape, gpui::Bounds::default())?;
    let solid = filled.vertices.as_chunks::<3>().0.iter().map(|corners| {
        let corner = |at: &gpui::PathVertex<gpui::Pixels>| {
            (at.xy_position.x.into(), at.xy_position.y.into())
        };
        let [a, b, c] = corners;
        [corner(a), corner(b), corner(c)]
    });
    shape.solid = solid.collect();
    shape.steps.clear();
    let solid = shape.solid.len() * TRIANGLE;
    rest.checked_sub(solid.saturating_mul(places))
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
