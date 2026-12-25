//! A gradient on a clipped outline.
//!
//! GPUI 0.3.12 stretches the gradient of a path over what its clip leaves of
//! it, and the host's GPUI over the whole outline. So the same gradient is said
//! again for the smaller box.

/// Left, top, width, height.
pub(super) type Frame = [f32; 4];

/// The axis of GPUI's gradient in a box: a unit vector, and the length of the
/// side that 0 to 1 spans.
fn axis(degrees: f64, [_, _, width, height]: [f64; 4]) -> Option<([f64; 2], f64)> {
    let radians = (degrees.rem_euclid(360.0) - 90.0).to_radians();
    let (mut y, mut x) = radians.sin_cos();
    if width > height {
        y *= height / width;
    } else {
        x *= width / height;
    }
    let length = x.hypot(y);
    if length.partial_cmp(&0.0) != Some(std::cmp::Ordering::Greater) {
        return None;
    }
    let side = if x.abs() > y.abs() { width } else { height };
    Some(([x / length, y / length], side))
}

fn centre([x, y, width, height]: [f64; 4]) -> [f64; 2] {
    [x + width / 2.0, y + height / 2.0]
}

/// The angle and the stops that make on `part` what `angle` and `stops` make on
/// `whole`. As they are when there is nothing to change, or no way to say it.
pub(super) fn reframed(angle: f32, stops: [f32; 2], whole: Frame, part: Frame) -> (f32, [f32; 2]) {
    let same = (angle, stops);
    let (whole, part) = (whole.map(f64::from), part.map(f64::from));
    let real = |frame: [f64; 4]| {
        let finite = frame.iter().all(|value| value.is_finite());
        finite && frame[2] > 0.0 && frame[3] > 0.0
    };
    if whole == part || !real(whole) || !real(part) {
        return same;
    }
    let Some((unit, side)) = axis(angle.into(), whole) else {
        return same;
    };
    // What GPUI scales down on the longer side again, scaled up before.
    let [mut x, mut y] = unit;
    if part[2] > part[3] {
        y *= part[2] / part[3];
    } else {
        x *= part[3] / part[2];
    }
    let own_side = if unit[0].abs() > unit[1].abs() {
        part[2]
    } else {
        part[3]
    };
    let (from, to) = (centre(whole), centre(part));
    let shift = (to[0] - from[0]) * unit[0] + (to[1] - from[1]) * unit[1];
    let moved = stops.map(|stop| {
        let along = (f64::from(stop) - 0.5) * side;
        (0.5 + (along - shift) / own_side) as f32
    });
    if moved[0] == moved[1] || !moved.iter().all(|stop| stop.is_finite()) {
        return same;
    }
    ((y.atan2(x).to_degrees() + 90.0) as f32, moved)
}

#[cfg(test)]
#[path = "gradient_tests.rs"]
mod tests;
