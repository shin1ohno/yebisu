//! Shapes: all neighbours of a mesh in one element, painted in order.
use crate::mod_view::{
    Scene,
    scene::{Shape, Spot, Step},
};
use gpui::{
    Bounds, Div, Hsla, Path, PathBuilder, Pixels, Point, Stateful, canvas, point, prelude::*, px,
    rgba,
};

/// Three corners of a filled area, not of a curve's edge.
const INSIDE: (Point<f32>, Point<f32>, Point<f32>) = {
    let inside = Point { x: 0., y: 1. };
    (inside, inside, inside)
};

/// The shapes node `index` draws, with their colours: its own, or the ones
/// it was made of.
pub(super) fn draw(element: Stateful<Div>, index: usize, scene: &Scene) -> Stateful<Div> {
    let shapes = shapes(index, scene);
    let paint = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let around = window.text_style().color;
            for (path, color) in shapes.iter().flat_map(|it| paths(it, bounds, around)) {
                window.paint_path(path, color);
            }
        },
    );
    element.child(paint.absolute().inset_0())
}

fn shapes(index: usize, scene: &Scene) -> Vec<Shape> {
    let own = [index];
    let batch = scene.node(index).map(|node| node.look.batch.as_slice());
    let batch = batch.filter(|batch| !batch.is_empty()).unwrap_or(&own);
    batch
        .iter()
        .filter_map(|&index| scene.node(index)?.look.shape.clone())
        .collect()
}

/// The corners and colour of each triangle node `index` paints at the origin.
#[cfg(test)]
pub(crate) fn painted(index: usize, scene: &Scene) -> Vec<([(f32, f32); 3], u32)> {
    let around = gpui::black();
    let shapes = shapes(index, scene);
    let paths = shapes
        .iter()
        .flat_map(|shape| paths(shape, Bounds::default(), around));
    paths
        .flat_map(|(path, color)| {
            let color = u32::from(gpui::Rgba::from(color));
            let corners = path.vertices.as_chunks::<3>().0.to_vec();
            corners.into_iter().map(move |corners| {
                let corner = |at: gpui::PathVertex<Pixels>| {
                    (at.xy_position.x.into(), at.xy_position.y.into())
                };
                (corners.map(corner), color)
            })
        })
        .collect()
}

/// What `shape` paints in `bounds`, in order; `around` is the text colour.
fn paths(shape: &Shape, bounds: Bounds<Pixels>, around: Hsla) -> Vec<(Path<Pixels>, Hsla)> {
    let mut paths = mesh(shape, bounds);
    let color = shape.color.map_or(around, |color| rgba(color).into());
    if !shape.solid.is_empty() {
        paths.push((filled(&shape.solid, bounds), color));
    }
    paths.extend(path(shape, bounds).map(|path| (path, color)));
    paths
}

/// The triangles of a mesh, neighbours of one colour together.
fn mesh(shape: &Shape, bounds: Bounds<Pixels>) -> Vec<(Path<Pixels>, Hsla)> {
    let alike = shape.mesh.chunk_by(|a, b| a.color == b.color);
    let paths = alike.map(|alike| {
        let color = alike.first().map_or(0, |triangle| triangle.color);
        let corners = alike.iter().map(|triangle| &triangle.corners);
        (filled(corners, bounds), rgba(color).into())
    });
    paths.collect()
}

fn filled<'a>(
    triangles: impl IntoIterator<Item = &'a [(f32, f32); 3]>,
    bounds: Bounds<Pixels>,
) -> Path<Pixels> {
    let mut path = Path::new(bounds.origin);
    for corners in triangles {
        let corner = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
        let [a, b, c] = corners.map(corner);
        path.push_triangle((a, b, c), INSIDE);
    }
    path
}

/// `None` for a shape without an area or with a command that has no sense.
pub(crate) fn path(shape: &Shape, bounds: Bounds<Pixels>) -> Option<Path<Pixels>> {
    let size = bounds.size;
    let part = |spot: Spot| {
        point(
            px(spot.0.within(size.width.into())),
            px(spot.1.within(size.height.into())),
        )
    };
    let at = |spot: Spot| bounds.origin + part(spot);
    if let Some([a, b, c]) = shape.triangle() {
        let (a, b, c) = (at(a), at(b), at(c));
        let mut path = Path::new(a);
        path.push_triangle((a, b, c), INSIDE);
        return Some(path);
    }
    if !matches!(shape.steps.first(), Some(Step::Move(_))) {
        return None;
    }
    let mut builder = match shape.stroke {
        Some(width) => PathBuilder::stroke(px(width)),
        None => PathBuilder::fill(),
    };
    for step in &shape.steps {
        match *step {
            Step::Move(to) => builder.move_to(at(to)),
            Step::Line(to) => builder.line_to(at(to)),
            Step::Curve(to, control) => builder.curve_to(at(to), at(control)),
            Step::Cubic(to, a, b) => builder.cubic_bezier_to(at(to), at(a), at(b)),
            Step::Arc {
                radii,
                rotation,
                large,
                sweep,
                to,
            } => builder.arc_to(part(radii), px(rotation), large, sweep, at(to)),
            Step::Close => builder.close(),
        }
    }
    builder.build().ok()
}
