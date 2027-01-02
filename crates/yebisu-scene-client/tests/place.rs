//! Where the picture goes, and that every translation agrees with it.

use std::time::{Duration, Instant};

use yebisu_scene_client::{Bounds, Insets, Placement, Point, Settled, Surroundings};
use yebisu_scene_wire::{Area, Scene};

/// An 11 inch iPad on its side.
fn ipad() -> Surroundings {
    Surroundings {
        width: 1194.0,
        height: 834.0,
        scale: 2.0,
        safe_area: Insets {
            top: 24.0,
            bottom: 20.0,
            ..Insets::default()
        },
        bar: 44.0,
        keyboard: 0.0,
    }
}

fn scene(width: u16, height: u16, scale: f32) -> Scene {
    Scene {
        width,
        height,
        scale,
        ..Scene::default()
    }
}

fn bounds(x: f32, y: f32, width: f32, height: f32) -> Bounds {
    Bounds {
        x,
        y,
        width,
        height,
    }
}

#[test]
fn the_window_is_what_the_bar_and_the_edges_leave() -> Result<(), &'static str> {
    let fit = ipad().fit().ok_or("no room")?;
    assert_eq!(fit.bounds, bounds(0.0, 68.0, 1194.0, 746.0));
    assert_eq!((fit.viewport.width, fit.viewport.height), (2388, 1492));
    assert_eq!(fit.viewport.scale, 2.0);
    // The keyboard reaches over the bottom inset instead of adding to it.
    let typing = Surroundings {
        keyboard: 398.0,
        ..ipad()
    };
    let fit = typing.fit().ok_or("no room")?;
    assert_eq!(fit.bounds, bounds(0.0, 68.0, 1194.0, 368.0));
    // The bar of a hardware keyboard may be lower than the inset.
    let shortcuts = Surroundings {
        keyboard: 12.0,
        ..ipad()
    };
    assert_eq!(shortcuts.fit(), ipad().fit());
    Ok(())
}

#[test]
fn edges_are_on_device_pixels() -> Result<(), &'static str> {
    // Sizes as an app zoom of 1.1 makes them.
    for scale in [1.0, 1.6, 2.0, 2.2, 3.0] {
        for step in 0..50 {
            let odd = step as f32 * 0.137;
            let around = Surroundings {
                width: 1194.0 / 1.1 - odd,
                height: 834.0 / 1.1 + odd,
                scale,
                safe_area: Insets {
                    top: 24.0 / 1.1,
                    right: odd,
                    bottom: 20.0 / 1.1,
                    left: odd / 2.0,
                },
                bar: 44.0,
                keyboard: 0.0,
            };
            let fit = around.fit().ok_or("no room")?;
            for edge in [
                fit.bounds.x,
                fit.bounds.y,
                fit.bounds.width,
                fit.bounds.height,
            ] {
                let pixels = edge * scale;
                assert!((pixels - pixels.round()).abs() < 0.01, "{pixels}");
            }
            // It never reaches under what surrounds it.
            let Insets {
                top,
                right,
                bottom,
                left,
            } = around.safe_area;
            assert!(fit.bounds.x >= left - 0.01);
            assert!(fit.bounds.y >= top + around.bar - 0.01);
            assert!(fit.bounds.x + fit.bounds.width <= around.width - right + 0.02);
            assert!(fit.bounds.y + fit.bounds.height <= around.height - bottom + 0.02);
            fit.viewport.check().map_err(|_| "a size no window has")?;
        }
    }
    Ok(())
}

#[test]
fn no_room_and_nonsense_give_no_size() {
    let broken = [
        Surroundings {
            keyboard: 700.0,
            ..ipad()
        },
        Surroundings {
            width: 60.0,
            ..ipad()
        },
        Surroundings {
            scale: f32::NAN,
            ..ipad()
        },
        Surroundings {
            scale: 0.0,
            ..ipad()
        },
        Surroundings {
            width: f32::INFINITY,
            scale: 100.0,
            ..ipad()
        },
        Surroundings {
            height: f32::NAN,
            ..ipad()
        },
        Surroundings::default(),
    ];
    for around in broken {
        assert_eq!(around.fit(), None, "{around:?}");
    }
    // A size above what the wire allows is cut to it.
    let huge = Surroundings {
        width: 10_000.0,
        height: 9_000.0,
        ..ipad()
    };
    let viewport = huge.fit().map(|fit| fit.viewport);
    assert_eq!(
        viewport.map(|size| (size.width, size.height)),
        Some((8192, 8192))
    );
}

#[test]
fn a_picture_of_the_asked_size_is_painted_one_to_one() -> Result<(), &'static str> {
    let fit = ipad().fit().ok_or("no room")?;
    let place = Placement::new(&fit, &scene(2388, 1492, 2.0));
    assert_eq!(place.bounds, fit.bounds);
    assert_eq!(place.per_pixel(), 0.5);
    // The caret on the screen is where the host painted it.
    let caret = Area {
        x: 100,
        y: 200,
        w: 2,
        h: 36,
    };
    assert_eq!(place.to_window(caret), bounds(50.0, 168.0, 1.0, 18.0));
    let host = place.to_host(Point { x: 50.0, y: 168.0 });
    assert_eq!(host, Some(Point { x: 50.0, y: 100.0 }));
    // The bar is not the window, and the far edges are outside.
    assert_eq!(place.to_host(Point { x: 50.0, y: 67.9 }), None);
    assert_eq!(
        place.to_host(Point {
            x: 1194.0,
            y: 100.0
        }),
        None
    );
    // A drag may leave it.
    let above = place.to_host_anywhere(Point { x: -4.0, y: 60.0 });
    assert_eq!(above, Point { x: -4.0, y: -8.0 });
    Ok(())
}

#[test]
fn other_sizes_are_centred_and_never_enlarged() -> Result<(), &'static str> {
    let fit = ipad().fit().ok_or("no room")?;
    // A setup window of 400 by 300 points.
    let small = Placement::new(&fit, &scene(800, 600, 2.0));
    assert_eq!(small.bounds, bounds(397.0, 291.0, 400.0, 300.0));
    // A picture from before the device was turned.
    let tall = scene(1668, 2212, 2.0);
    let old = Placement::new(&fit, &tall);
    assert!(old.per_pixel() < 0.5);
    assert!(old.bounds.width <= fit.bounds.width + 0.01);
    assert!(old.bounds.height <= fit.bounds.height + 0.01);
    for (x, y) in [(0, 0), (1668, 2212), (400, 900)] {
        let corner = old.to_window(Area { x, y, w: 0, h: 0 });
        let back = old.to_host_anywhere(Point {
            x: corner.x,
            y: corner.y,
        });
        assert!((back.x - f32::from(x) / 2.0).abs() < 0.01, "{back:?}");
        assert!((back.y - f32::from(y) / 2.0).abs() < 0.01, "{back:?}");
    }
    let step = old.distance_to_host(10.0);
    assert!(step > 10.0, "a finger on a smaller picture moves farther");
    Ok(())
}

#[test]
fn a_size_must_settle() {
    let start = Instant::now();
    let after = |ms: u64| start + Duration::from_millis(ms);
    let mut settled = Settled::new(Duration::from_millis(150));
    assert_eq!(
        settled.offer(1, after(0)),
        Some(1),
        "the first counts at once"
    );
    assert_eq!(settled.offer(1, after(10)), None);
    // Sixty sizes a second while the edge of the window is dragged.
    for step in 0..60 {
        assert_eq!(settled.offer(100 + step, after(20 + step * 16)), None);
    }
    let last = after(20 + 59 * 16);
    assert_eq!(settled.due(), Some(last + Duration::from_millis(150)));
    let calm = last + Duration::from_millis(149);
    assert_eq!(settled.offer(159, calm), None);
    let calm = last + Duration::from_millis(150);
    assert_eq!(settled.offer(159, calm), Some(159));
    assert_eq!(settled.offer(159, calm), None);
    assert_eq!(settled.due(), None);
    // There and back again asks for nothing.
    assert_eq!(settled.offer(200, calm), None);
    assert_eq!(settled.offer(159, calm), None);
    assert_eq!(settled.offer(159, calm + Duration::from_secs(9)), None);
}
