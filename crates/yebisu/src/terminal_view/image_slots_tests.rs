//! How long pictures and their places are kept, and which goes first when
//! the budget is spent.
use super::super::{IDLE, MAX_TEXTURE_BYTES};
use super::*;
use gpui::{Empty, TestAppContext, VisualTestContext, point, px, size};
use sheprd_client::{
    SurfaceImages,
    protocol::{SurfaceGraphicsAsset, SurfaceGraphicsAssetKey, SurfaceGraphicsFormat},
};

/// One 1 x 1 picture placed in the first cell of `pane`.
struct Scene {
    pane: &'static str,
    images: SurfaceImages,
    placements: Vec<SurfaceGraphicsPlacement>,
}

fn scene(pane: &'static str, value: u8) -> Scene {
    let key = SurfaceGraphicsAssetKey {
        source: SurfaceGraphicsSource::Terminal {
            target: SurfaceGraphicsTarget::Pane {
                pane_id: pane.into(),
            },
            image_id: 1,
        },
        image_width: 1,
        image_height: 1,
        format: SurfaceGraphicsFormat::Rgba,
        data_len: 4,
        data_fingerprint: value.into(),
    };
    let asset = SurfaceGraphicsAsset {
        key: key.clone(),
        data: vec![value; 4],
    };
    Scene {
        pane,
        images: [asset].into_iter().collect(),
        placements: vec![SurfaceGraphicsPlacement {
            asset: key,
            logical_placement_id: 1,
            x: 0,
            y: 0,
            cols: 1,
            rows: 1,
            source_x: 0,
            source_y: 0,
            source_width: 0,
            source_height: 0,
            x_offset: 0,
            y_offset: 0,
            z: 0,
            scrollback_offset: 0,
        }],
    }
}

/// One window frame of `scenes`: the first byte of each picture shown.
fn frame(cache: &mut ImageCache, scenes: &[&Scene], cx: &mut VisualTestContext) -> Vec<Option<u8>> {
    cache.begin_frame();
    scenes
        .iter()
        .map(|scene| {
            let images = PlacedImages {
                placements: &scene.placements,
                images: &scene.images,
                ready: &[],
                target: ImageTarget::Pane(scene.pane),
            };
            let origin = point(px(0.), px(0.));
            let grid = Bounds::new(origin, size(px(100.), px(100.)));
            let placed =
                cx.update(|window, cx| cache.prepare(images, origin, (10., 20.), grid, window, cx));
            let (_, _, texture) = placed.first()?;
            texture.as_bytes(0)?.first().copied()
        })
        .collect()
}

/// The picture being replaced makes room for the new one, not the picture
/// of another pane, which would go blank until it was decoded again.
#[gpui::test]
fn a_replacement_takes_the_room_of_the_old_picture(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut cache = ImageCache::default();
    let (beside, old, new) = (scene("p1", 1), scene("p2", 2), scene("p2", 3));
    frame(&mut cache, &[&beside, &old], cx);
    cx.run_until_parked();
    assert_eq!(frame(&mut cache, &[&beside, &old], cx), [Some(1), Some(2)]);
    // Each is charged half the budget without allocating it.
    for entry in cache.entries.values_mut() {
        entry.bytes = MAX_TEXTURE_BYTES / 2;
    }
    cache.bytes = MAX_TEXTURE_BYTES;
    assert_eq!(frame(&mut cache, &[&beside, &new], cx), [Some(1), Some(2)]);
    cx.run_until_parked();
    assert_eq!(frame(&mut cache, &[&beside, &new], cx), [Some(1), Some(3)]);
    assert_eq!(cache.kept(), (2, MAX_TEXTURE_BYTES / 2 + 4));
}

/// Nothing is painted while nobody touches the screen, so the first key after
/// a minute must not find the picture gone.
#[gpui::test]
fn a_picture_looked_at_for_minutes_does_not_blink(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut cache = ImageCache::default();
    let picture = scene("p1", 1);
    frame(&mut cache, &[&picture], cx);
    cx.run_until_parked();
    assert_eq!(frame(&mut cache, &[&picture], cx), [Some(1)]);
    let later = Instant::now() + IDLE * 5;
    cache.begin_frame();
    assert!(cache.begin(later).is_empty(), "released while on screen");
    assert_eq!((cache.kept().0, cache.slots.slots.len()), (1, 1));
    // No longer drawn, it goes, and with it the place it had.
    for _ in 0..2 {
        cache.begin_frame();
    }
    assert_eq!(cache.begin(later).len(), 1);
    assert_eq!((cache.kept(), cache.slots.slots.len()), ((0, 0), 0));
}
