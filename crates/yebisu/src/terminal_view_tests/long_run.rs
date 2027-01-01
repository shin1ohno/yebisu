//! Issue 560: a painter that draws busy terminals all day keeps a bounded
//! amount of text and images.
use super::*;
use sheprd_client::{
    SurfaceImages,
    protocol::{
        SurfaceGraphicsAsset, SurfaceGraphicsAssetKey, SurfaceGraphicsFormat,
        SurfaceGraphicsPlacement, SurfaceGraphicsSource, SurfaceGraphicsTarget,
    },
};
use std::time::{Duration, Instant};

const COLUMNS: u16 = 80;
const ROWS: u16 = 24;

/// Busy output: ASCII beside characters that were not seen for a long time,
/// in ever new colours.
fn output(turn: u32) -> FrameData {
    let cells = (0..u32::from(COLUMNS) * u32::from(ROWS))
        .map(|n| {
            let symbol = if n % 16 == 0 {
                char::from_u32(0x4e00 + (turn * 120 + n / 16) % 20_000)
            } else {
                char::from_u32(0x21 + (turn + n) % 94)
            };
            CellData {
                fg: 0x0200_0000 | (turn.wrapping_mul(7_919) + n) & 0xff_ffff,
                ..cell(&symbol.unwrap_or(' ').to_string())
            }
        })
        .collect();
    FrameData {
        width: COLUMNS,
        height: ROWS,
        cells,
        cursor: None,
        hyperlinks: vec![],
        graphics: vec![],
    }
}

/// A new 64 x 64 image, as a program that plots all day sends.
fn image(serial: u32) -> (Arc<SurfaceImages>, Arc<[SurfaceGraphicsPlacement]>) {
    let key = SurfaceGraphicsAssetKey {
        source: SurfaceGraphicsSource::Terminal {
            target: SurfaceGraphicsTarget::Pane {
                pane_id: "p1".into(),
            },
            image_id: serial,
        },
        image_width: 64,
        image_height: 64,
        format: SurfaceGraphicsFormat::Rgba,
        data_len: 64 * 64 * 4,
        data_fingerprint: u64::from(serial),
    };
    let images = [SurfaceGraphicsAsset {
        key: key.clone(),
        data: vec![0x7f; 64 * 64 * 4],
    }];
    let placement = SurfaceGraphicsPlacement {
        asset: key,
        logical_placement_id: 1,
        x: 0,
        y: 0,
        cols: 8,
        rows: 4,
        source_x: 0,
        source_y: 0,
        source_width: 0,
        source_height: 0,
        x_offset: 0,
        y_offset: 0,
        z: 1,
        scrollback_offset: 0,
    };
    (
        Arc::new(images.into_iter().collect()),
        Arc::from([placement]),
    )
}

#[gpui::test]
fn issue_560_a_day_of_busy_output_keeps_bounded_memory(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let painter = std::rc::Rc::new(std::cell::RefCell::new(TerminalPainter::default()));
    let mut placed = image(0);
    let (mut most_images, mut most_lines) = (0, 0);
    let mut painted_images = 0;
    for turn in 0..5_000_u32 {
        if turn % 10 == 0 {
            placed = image(turn / 10);
        }
        // Another size every 500 frames, back and forth.
        let size_now = if turn / 500 % 2 == 0 { 14. } else { 17. };
        painter
            .borrow_mut()
            .set_appearance(size_now, 20., Theme::default());
        let (drawn, frame, (images, placements)) = (painter.clone(), output(turn), placed.clone());
        cx.draw(Point::default(), size(px(1000.), px(600.)), |_, _| {
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    drawn.borrow_mut().paint_frame(
                        &frame,
                        bounds.origin,
                        None,
                        Ground::Opaque,
                        10.,
                        &font("Menlo"),
                        &[],
                        &[],
                        None,
                        Some(PlacedImages {
                            ready: &[],
                            placements: &placements,
                            images: &images,
                            target: ImageTarget::Main,
                        }),
                        window,
                        cx,
                    );
                },
            )
            .size_full()
        });
        // Finishes the decode the paint started.
        cx.run_until_parked();
        let mut painter = painter.borrow_mut();
        painted_images += std::mem::take(&mut painter.painted_images).len();
        painted::take();
        let (entries, bytes) = painter.images.kept();
        assert!(entries <= 128, "frame {turn}: {entries} images kept");
        assert!(bytes <= 256 * 1024 * 1024, "frame {turn}: {bytes} bytes");
        let lines = painter.glyphs.len();
        assert!(lines <= 4_096, "frame {turn}: {lines} symbols kept");
        assert!(
            painter.glyphs.bytes <= 16 * 1024 * 1024,
            "frame {turn}: {} bytes of symbols",
            painter.glyphs.bytes
        );
        most_images = most_images.max(entries);
        most_lines = most_lines.max(lines);
    }
    // The run did reach the bound of the text it checks. Of the images only the
    // one shown and the one that replaces it are ever kept (#22).
    assert_eq!((most_images, most_lines), (2, 4_096));
    assert!(painted_images >= 4_000, "{painted_images} images painted");
    // The images are gone and nobody looks at them for a minute.
    let mut painter = painter.borrow_mut();
    for _ in 0..3 {
        painter.images.begin_frame();
    }
    let _ = painter
        .images
        .begin(Instant::now() + Duration::from_secs(60));
    assert_eq!(painter.images.kept(), (0, 0));
}
