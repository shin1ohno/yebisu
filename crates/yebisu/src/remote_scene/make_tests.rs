use super::*;

#[test]
fn a_tint_puts_the_coverage_into_the_alpha() {
    let half = Rgba::new(10, 20, 30, 128);
    assert_eq!(
        tinted(&[0, 128, 255], half),
        // Blue first; the colour stays where nothing is covered, so that a
        // filter between two pixels does not darken it.
        [30, 20, 10, 0, 30, 20, 10, 64, 30, 20, 10, 128]
    );
}

#[test]
fn products_are_rounded_to_the_nearest() {
    for a in 0..=255_u8 {
        assert_eq!(scaled(a, 255), a);
        assert_eq!(scaled(255, a), a);
        for b in 0..=255_u8 {
            let exact = f64::from(a) * f64::from(b) / 255.0;
            assert!((f64::from(scaled(a, b)) - exact).abs() <= 0.5);
        }
    }
}

#[test]
fn the_box_of_a_turned_mask_holds_all_of_it() {
    let rect = Rect {
        x: 100,
        y: 50,
        w: 10,
        h: 4,
    };
    let quarter = Matrix {
        linear: [0.0, -1.0, 1.0, 0.0],
        translation: [4.0, 0.0],
    };
    let own = Rect {
        x: 0,
        y: 0,
        w: 4,
        h: 10,
    };
    assert_eq!(pose_box(rect, &quarter), own, "relative to its own corner");
    let far = Rect {
        x: i32::MAX - 2,
        y: 0,
        w: 9,
        h: 9,
    };
    assert_eq!(
        crop(far, own),
        Rect {
            w: 0,
            ..crop(far, own)
        }
    );
}
