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

/// A spinner turns a mask a little further for every picture.
#[test]
fn a_spinner_does_not_fill_the_store() -> Result<(), yebisu_scene_wire::Error> {
    let tile = Tile::new(TileFormat::Coverage, 16, 16, vec![200; 256])?;
    let mut store = Store::with_budget(256 * 1024);
    let color = Rgba::new(1, 2, 3, 255);
    let kept = store.mask(1, 7, &tile, color).map(|image| image.id);
    let rect = Rect {
        x: 0,
        y: 0,
        w: 16,
        h: 16,
    };
    let clip = Area::window(100, 100);
    for step in 0..2_000 {
        store.next_picture(vec![1]);
        let (sin, cos) = (step as f32 / 50.0).sin_cos();
        let matrix = Matrix {
            linear: [cos, -sin, sin, cos],
            translation: [8.0 - 8.0 * cos + 8.0 * sin, 8.0 - 8.0 * sin - 8.0 * cos],
        };
        let posed = store.posed(1, 7, &tile, color, (rect, &matrix, clip));
        assert!(posed.is_some(), "picture {step}");
        drop(store.turned.take_evicted());
    }
    assert!(store.bytes() <= 256 * 1024 && store.len() < 64);
    let again = store.mask(1, 7, &tile, color).map(|image| image.id);
    assert_eq!(kept, again, "the masks that stand still are not touched");
    Ok(())
}

/// A mod that turns a mask as large as the window costs itself, not the app.
#[test]
fn one_picture_samples_only_so_much() -> Result<(), yebisu_scene_wire::Error> {
    let tile = Tile::new(TileFormat::Coverage, 1, 1, vec![255])?;
    let mut store = Store::default();
    store.next_picture(vec![1]);
    let clip = Area::window(8192, 8192);
    let mut painted = 0;
    for step in 1..=10_u32 {
        let rect = Rect {
            x: 0,
            y: 0,
            w: 1000 + step,
            h: 1000,
        };
        let matrix = Matrix {
            linear: [1.0, 0.1, 0.0, 1.0],
            translation: [0.0, 0.0],
        };
        let color = Rgba::new(1, 2, 3, 255);
        let posed = store.posed(1, 7, &tile, color, (rect, &matrix, clip));
        painted += u32::from(posed.is_some());
    }
    assert_eq!(painted, 1);
    Ok(())
}
