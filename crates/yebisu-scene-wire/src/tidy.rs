//! Brings a scene into one form before it is compared and sent: nothing that
//! paints nothing, no clip that cuts nothing, nothing a receiver refuses.

use crate::{
    Op, Scene,
    geometry::{Fix, Matrix, Rgba},
    limits::{MAX_PATTERN, MAX_SIGMA, MAX_THICKNESS, MIN_PATTERN, MIN_STOP_DISTANCE},
    load::Load,
    merge::merge_quads,
    op::{Background, Paint},
};

/// Two stops at one place become a step this wide.
const STEP: f32 = 1e-3;

pub(crate) struct Tidy {
    pub ops: Vec<Op>,
    /// Operations left out although they would show: broken values, tiles
    /// that are gone, more than the painter has to do for one picture.
    pub omitted: usize,
}

pub(crate) fn tidy(scene: &Scene) -> Tidy {
    let window = scene.area();
    let mut visible = Kept::default();
    for op in &scene.ops {
        let clip = op.clip.crop(window.rect());
        visible.push(op, (!clip.is_empty()).then_some(Op { clip, ..*op }));
    }
    let mut kept = Kept::default();
    let mut omitted = 0;
    for op in &merge_quads(&visible.ops) {
        let Some(paint) = simplified(op) else {
            kept.push(op, None);
            continue;
        };
        let mut op = Op { paint, ..*op };
        if paint.check(scene).is_err() {
            omitted += 1;
            kept.push(&op, None);
            continue;
        }
        if let Some(extent) = paint.extent(scene) {
            let shown = op.clip.crop(extent);
            if shown.is_empty() {
                kept.push(&op, None);
                continue;
            }
            if let Paint::Fill { color, .. } = paint {
                let rect = shown.rect();
                op.paint = Paint::Fill { rect, color };
                op.clip = window;
            } else if extent.is_inside(op.clip.rect()) {
                op.clip = window;
            }
        }
        kept.push(&op, Some(op));
    }
    let (ops, above) = bearable(kept.ops, scene);
    Tidy {
        ops,
        omitted: omitted + above,
    }
}

/// The operations whose sums stay within the limits, and how many were left out.
/// Counted from the front: what lies on top is what the person looks at.
fn bearable(ops: Vec<Op>, scene: &Scene) -> (Vec<Op>, usize) {
    let mut load = Load::new(scene.area());
    let refused: Vec<bool> = ops
        .iter()
        .rev()
        .map(|op| load.add(op, scene).is_err())
        .collect();
    let omitted = refused.iter().filter(|refused| **refused).count();
    if omitted == 0 {
        return (ops, 0);
    }
    let mut kept = Kept::default();
    for (op, refused) in ops.iter().zip(refused.into_iter().rev()) {
        kept.push(op, (!refused).then_some(*op));
    }
    (kept.ops, omitted)
}

/// Operations so far; a group mark survives the operation that carried it.
#[derive(Default)]
struct Kept {
    ops: Vec<Op>,
    group: bool,
}

impl Kept {
    fn push(&mut self, original: &Op, kept: Option<Op>) {
        self.group |= original.group;
        if let Some(op) = kept {
            self.ops.push(Op {
                group: std::mem::take(&mut self.group),
                ..op
            });
        }
    }
}

/// The paint in its simplest form; `None` when it paints nothing.
fn simplified(op: &Op) -> Option<Paint> {
    Some(match op.paint {
        Paint::Fill { rect, color } => Paint::Fill {
            // Cut first: a fill may reach outside the coordinate range.
            rect: op.clip.crop(rect).rect(),
            color: seen(color)?,
        },
        Paint::Quad {
            rect,
            background,
            border,
            radii,
            widths,
            dashed,
        } => {
            let background = repaired(background);
            let bordered = border.a > 0 && widths != [Fix::ZERO; 4];
            match background {
                _ if bordered => Paint::Quad {
                    rect,
                    background,
                    border,
                    radii,
                    widths,
                    dashed,
                },
                background if background.is_clear() => return None,
                Background::Solid(color) if radii == [Fix::ZERO; 4] => Paint::Fill {
                    rect: op.clip.crop(rect).rect(),
                    color,
                },
                background => Paint::Quad {
                    rect,
                    background,
                    border: Rgba::default(),
                    radii,
                    widths: [Fix::ZERO; 4],
                    dashed: false,
                },
            }
        }
        Paint::Shadow {
            shape,
            radii,
            sigma,
            color,
            inset,
        } => Paint::Shadow {
            shape,
            radii,
            sigma: sigma.min(Fix::from_px(MAX_SIGMA)),
            color: seen(color)?,
            inset,
        },
        Paint::Path {
            path,
            x,
            y,
            background,
        } => {
            let background = repaired(background);
            if background.is_clear() {
                return None;
            }
            Paint::Path {
                path,
                x,
                y,
                background,
            }
        }
        Paint::Line {
            x,
            y,
            width,
            thickness,
            color,
            wavy,
        } => Paint::Line {
            x,
            y,
            width,
            thickness: thickness.clamp(1, MAX_THICKNESS),
            color: seen(color)?,
            wavy,
        },
        Paint::Mask {
            tile,
            rect,
            color,
            matrix,
        } => {
            // Something scaled to nothing, as animations do at their start.
            if rect.is_empty() || matrix.is_some_and(|matrix| flattens(&matrix)) {
                return None;
            }
            Paint::Mask {
                tile,
                rect,
                color: seen(color)?,
                matrix,
            }
        }
        Paint::Image { rect, opacity, .. } if rect.is_empty() || opacity == 0 => return None,
        paint @ (Paint::Image { .. } | Paint::Hole { .. }) => paint,
    })
}

fn seen(color: Rgba) -> Option<Rgba> {
    (color.a > 0).then_some(color)
}

fn flattens(matrix: &Matrix) -> bool {
    let [xx, xy, yx, yy] = matrix.linear;
    (xx * yy - xy * yx).abs() < crate::limits::MIN_DETERMINANT
}

/// Values a painter could not divide by, replaced by what they look like.
fn repaired(background: Background) -> Background {
    match background {
        Background::Linear {
            oklab,
            angle,
            stops: [mut from, mut to],
        } => {
            if (to.at - from.at).abs() < MIN_STOP_DISTANCE {
                if from.at > 0.0 {
                    from.at = to.at - STEP;
                } else {
                    to.at = from.at + STEP;
                }
            }
            Background::Linear {
                oklab,
                angle,
                stops: [from, to],
            }
        }
        Background::Slash {
            color,
            width,
            interval,
        } if width + interval < MIN_PATTERN || width + interval > MAX_PATTERN => {
            Background::Solid(color)
        }
        Background::Checker { color, cell } if cell < MIN_PATTERN => Background::Solid(color),
        Background::Checker { color, cell } => Background::Checker {
            color,
            cell: cell.min(MAX_PATTERN),
        },
        other => other,
    }
}
