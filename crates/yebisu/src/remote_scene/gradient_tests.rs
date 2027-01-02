//! Compares colours, by the closed form of GPUI's shader, between the whole
//! outline and what GPUI makes of the clipped one.
use super::*;

/// Where between the two stops a point is.
fn mix(angle: f32, stops: [f32; 2], frame: Frame, [x, y]: [f64; 2]) -> f64 {
    let frame = frame.map(f64::from);
    let (unit, side) = axis(angle.into(), frame).unwrap_or(([1.0, 0.0], 1.0));
    let [cx, cy] = centre(frame);
    let along = (x - cx) * unit[0] + (y - cy) * unit[1];
    let [from, to] = stops.map(|stop| (f64::from(stop) - 0.5) * side);
    ((along - from) / (to - from)).clamp(0.0, 1.0)
}

/// Numbers that look random and are the same every time.
fn numbers() -> impl FnMut(f32, f32) -> f32 {
    let mut state = 0x2545_f491_4f6c_dd1d_u64;
    move |low, high| {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        low + (high - low) * (state % 10_000) as f32 / 10_000.0
    }
}

#[test]
fn a_clipped_gradient_keeps_its_colours() {
    let mut next = numbers();
    let mut worst = 0.0_f64;
    for _ in 0..5_000 {
        let whole = [
            next(-50.0, 50.0),
            next(-50.0, 50.0),
            next(4.0, 400.0),
            next(4.0, 400.0),
        ];
        let part = [
            whole[0] + whole[2] * next(0.0, 0.5),
            whole[1] + whole[3] * next(0.0, 0.5),
            whole[2] * next(0.1, 0.5),
            whole[3] * next(0.1, 0.5),
        ];
        let angle = next(-720.0, 720.0);
        let stops = [next(-0.2, 0.4), next(0.6, 1.2)];
        let (own_angle, own_stops) = reframed(angle, stops, whole, part);
        for _ in 0..8 {
            let x = f64::from(part[0]) + f64::from(part[2]) * f64::from(next(0.0, 1.0));
            let y = f64::from(part[1]) + f64::from(part[3]) * f64::from(next(0.0, 1.0));
            let wanted = mix(angle, stops, whole, [x, y]);
            let made = mix(own_angle, own_stops, part, [x, y]);
            worst = worst.max((wanted - made).abs());
        }
    }
    // Far less than one step of a colour.
    assert!(worst < 1.0 / 2_000.0, "{worst}");
}

#[test]
fn nothing_changes_where_nothing_is_clipped_or_real() {
    let whole = [0.0, 0.0, 30.0, 20.0];
    let same = (33.0, [0.0, 1.0]);
    assert_eq!(reframed(33.0, [0.0, 1.0], whole, whole), same);
    for part in [
        [0.0, 0.0, 0.0, 20.0],
        [0.0, 0.0, -3.0, 20.0],
        [f32::NAN, 0.0, 3.0, 20.0],
        [0.0, 0.0, f32::INFINITY, 20.0],
    ] {
        assert_eq!(reframed(33.0, [0.0, 1.0], whole, part), same);
    }
    let (_, stops) = reframed(90.0, [0.5, 0.5], whole, [10.0, 0.0, 5.0, 20.0]);
    assert_eq!(stops, [0.5, 0.5], "a hard edge stays as it was sent");
}
