//! What drawing an SVG holds and does. resvg makes a layer for a group that is
//! translucent, clipped, masked or filtered, up to 25 times the picture, and
//! one for a pattern or a step of a filter as large as the file says. It has
//! no limit, and a failed allocation ends the app, so this follows it and
//! counts before anything is drawn.
use super::decode::VECTOR_SIDE;
use usvg::{
    Group, Node, Paint, Path, Pattern, Transform, Tree,
    filter::{Filter, Kind},
};

/// The bytes of all layers held at one time.
const HELD: f64 = 256. * 1_048_576.;
/// The pixels written, or what takes as long as one.
const WORK: f64 = 2_000_000_000.;
/// What an element takes besides its pixels, and a point of its path.
const ELEMENT: f64 = 2_000.;
const POINT: f64 = 50.;
/// A dash of a line, in work and in bytes; there are no more in one path.
const DASH: f64 = 500.;
const DASH_BYTES: f64 = 200.;
const DASHES: f64 = 1_000_000.;
/// A pixel of a filter's step, and the ones that look at many for each.
const STEP: f64 = 8.;
const BLUR: f64 = 64.;
const NEAR: f64 = 16.;
const OCTAVE: f64 = 64.;
/// The smallest longest side a picture is drawn at before it is refused.
const LEAST: u32 = 64;

/// Width and height of what is drawn on.
type Canvas = (f64, f64);

struct Cost {
    /// Left, top, right and bottom of the largest layer.
    most: [f64; 4],
    work: f64,
}

/// The longest side `tree` can be drawn at in the memory and time of one
/// picture; `None` when there is none.
pub(super) fn largest_side(tree: &Tree) -> Option<u32> {
    let mut side = VECTOR_SIDE;
    while side >= LEAST {
        if fits(tree, side) {
            return Some(side);
        }
        side /= 2;
    }
    None
}

fn fits(tree: &Tree, side: u32) -> bool {
    let long = f64::from(side);
    let mut cost = Cost {
        most: [-2. * long, -2. * long, 3. * long, 3. * long],
        work: 0.,
    };
    let (width, height) = (tree.size().width(), tree.size().height());
    let scale = Transform::from_scale(side as f32 / width, side as f32 / height);
    let held = long * long * 4.;
    let drawn = cost.children(tree.root(), scale, (long, long), held);
    drawn.is_some()
}

impl Cost {
    /// `None` when it is too much.
    fn add(&mut self, work: f64, held: f64) -> Option<()> {
        self.work += work;
        // Not a number is too much as well.
        (self.work <= WORK && held <= HELD).then_some(())
    }

    fn children(&mut self, group: &Group, at: Transform, on: Canvas, held: f64) -> Option<()> {
        for node in group.children() {
            self.add(ELEMENT, held)?;
            match node {
                Node::Group(group) => self.group(group, at, on, held)?,
                Node::Path(path) => self.path(path, at, on, held)?,
                Node::Text(text) => self.group(text.flattened(), at, on, held)?,
                // An emoji: a file's own pictures are refused.
                Node::Image(_) => self.add(on.0 * on.1, held + on.0 * on.1 * 4.)?,
            }
        }
        Some(())
    }

    fn group(&mut self, group: &Group, at: Transform, on: Canvas, held: f64) -> Option<()> {
        let at = at.pre_concat(group.transform());
        if !group.should_isolate() {
            return self.children(group, at, on, held);
        }
        let Some(bounds) = group.layer_bounding_box().transform(at) else {
            return Some(());
        };
        let [left, top, right, bottom] = self.most;
        let x = (f64::from(bounds.left()) - 2.).max(left);
        let y = (f64::from(bounds.top()) - 2.).max(top);
        let layer = (
            ((f64::from(bounds.right()) + 3.).min(right) - x).max(0.),
            ((f64::from(bounds.bottom()) + 3.).min(bottom) - y).max(0.),
        );
        let at = Transform::from_translate(-x as f32, -y as f32).pre_concat(at);
        let pixels = layer.0 * layer.1;
        let held = held + pixels * 4.;
        self.add(pixels, held)?;
        self.children(group, at, layer, held)?;
        for filter in group.filters() {
            self.filter(filter, at, held)?;
        }
        let mut clip = group.clip_path();
        let mut layers = held;
        while let Some(next) = clip {
            layers += pixels * 5.;
            self.add(pixels * 2., layers)?;
            let at = at.pre_concat(next.transform());
            self.children(next.root(), at, layer, layers)?;
            clip = next.clip_path();
        }
        let mut mask = group.mask();
        while let Some(next) = mask {
            layers += pixels * 5.;
            self.add(pixels * 2., layers)?;
            self.children(next.root(), at, layer, layers)?;
            mask = next.mask();
        }
        Some(())
    }

    fn path(&mut self, path: &Path, at: Transform, on: Canvas, held: f64) -> Option<()> {
        if !path.is_visible() {
            return Some(());
        }
        let points = path.data().points();
        self.add(points.len() as f64 * POINT, held)?;
        let bounds = path.stroke_bounding_box();
        let seen = bounds.to_non_zero_rect().and_then(|it| it.transform(at));
        let long = |from: f32, to: f32, side: f64| {
            (f64::from(to).min(side) - f64::from(from).max(0.)).max(1.)
        };
        // A line has no box of its own, and takes no more than its own pixels.
        let pixels = seen.map_or(on.0 + on.1, |it| {
            long(it.left(), it.right(), on.0) * long(it.top(), it.bottom(), on.1)
        });
        if let Some(fill) = path.fill() {
            self.add(pixels, held)?;
            self.paint(fill.paint(), at, held)?;
        }
        let Some(stroke) = path.stroke() else {
            return Some(());
        };
        let mut held = held;
        if let Some(dashes) = stroke.dasharray() {
            let period: f64 = dashes.iter().copied().map(f64::from).sum();
            let ends = points.iter().zip(points.iter().skip(1));
            let long = ends.map(|(a, b)| f64::from((a.x - b.x).hypot(a.y - b.y)));
            let count = (long.sum::<f64>() / period * dashes.len() as f64).min(DASHES);
            held += count * DASH_BYTES;
            self.add(count * DASH, held)?;
        }
        self.add(pixels, held)?;
        self.paint(stroke.paint(), at, held)
    }

    fn paint(&mut self, paint: &Paint, at: Transform, held: f64) -> Option<()> {
        match paint {
            Paint::Pattern(pattern) => self.pattern(pattern, at, held),
            _ => Some(()),
        }
    }

    fn pattern(&mut self, pattern: &Pattern, at: Transform, held: f64) -> Option<()> {
        let (x, y) = at.pre_concat(pattern.transform()).get_scale();
        let rect = pattern.rect();
        let tile = (
            f64::from(rect.width()) * f64::from(x),
            f64::from(rect.height()) * f64::from(y),
        );
        let held = held + tile.0 * tile.1 * 4.;
        self.add(ELEMENT + tile.0 * tile.1, held)?;
        self.children(pattern.root(), Transform::from_scale(x, y), tile, held)
    }

    fn filter(&mut self, filter: &Filter, at: Transform, held: f64) -> Option<()> {
        let Some(region) = filter.rect().transform(at) else {
            return Some(());
        };
        let (wide, high) = (
            f64::from(region.width()) + 2.,
            f64::from(region.height()) + 2.,
        );
        let pixels = wide * high;
        let (x, y) = at.get_scale();
        let near = |radius: f32, scale: f32, side: f64| {
            (f64::from(radius) * f64::from(scale))
                .ceil()
                .mul_add(2., 0.)
                .min(side)
        };
        // The steps' results are kept to the end; one makes up to three more.
        let mut held = held + pixels * 12.;
        for step in filter.primitives() {
            let each = match step.kind() {
                Kind::Morphology(it) => {
                    let wide = near(it.radius_x().get(), x, wide);
                    NEAR * wide * near(it.radius_y().get(), y, high)
                }
                Kind::ConvolveMatrix(it) => {
                    let matrix = it.matrix();
                    NEAR * f64::from(matrix.columns()) * f64::from(matrix.rows())
                }
                Kind::Turbulence(it) => OCTAVE * f64::from(it.num_octaves()),
                Kind::GaussianBlur(_) | Kind::DropShadow(_) => BLUR,
                Kind::Merge(it) => STEP * it.inputs().len() as f64,
                // It names a file or another part; both are refused before.
                Kind::Image(_) => return None,
                _ => STEP,
            };
            held += pixels * 4.;
            self.add(ELEMENT + pixels * (STEP + each), held)?;
        }
        Some(())
    }
}
