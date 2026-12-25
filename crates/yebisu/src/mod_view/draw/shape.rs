//! Shapes: all neighbours of a mesh in one element, painted in order.
use crate::mod_view::{
    Scene,
    scene::{Shape, Spot, Step},
};
use gpui::{
    Bounds, Div, Path, PathBuilder, Pixels, Point, Stateful, Window, canvas, point, prelude::*, px,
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
    let own = [index];
    let Some(node) = scene.node(index) else {
        return element;
    };
    let batch = if node.look.batch.is_empty() {
        own.as_slice()
    } else {
        node.look.batch.as_slice()
    };
    let shapes: Vec<Shape> = batch
        .iter()
        .filter_map(|&index| scene.node(index)?.look.shape.clone())
        .collect();
    let paint = canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let around = window.text_style().color;
            for shape in &shapes {
                mesh(shape, bounds, window);
                let Some(path) = path(shape, bounds) else {
                    continue;
                };
                match shape.color {
                    Some(color) => window.paint_path(path, rgba(color)),
                    None => window.paint_path(path, around),
                }
            }
        },
    );
    element.child(paint.absolute().inset_0())
}

/// Paints the triangles of a mesh, neighbours of one colour together.
fn mesh(shape: &Shape, bounds: Bounds<Pixels>, window: &mut Window) {
    for alike in shape.mesh.chunk_by(|a, b| a.color == b.color) {
        let mut path = Path::new(bounds.origin);
        let mut color = 0;
        for triangle in alike {
            color = triangle.color;
            let corner = |(x, y): (f32, f32)| bounds.origin + point(px(x), px(y));
            let [a, b, c] = triangle.corners.map(corner);
            path.push_triangle((a, b, c), INSIDE);
        }
        window.paint_path(path, rgba(color));
    }
}

/// `None` for a shape without an area or with a command that has no sense.
fn path(shape: &Shape, bounds: Bounds<Pixels>) -> Option<Path<Pixels>> {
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
