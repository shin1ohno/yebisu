//! What a placed Kitty image does from one frame to the next, and between
//! which layers it is painted. Rivals and the official app lost images here:
//! herdr-app #501, #1099 and #1197.
use super::*;
use sheprd_client::{
    SurfaceImages,
    protocol::{
        SurfaceGraphicsAsset, SurfaceGraphicsAssetKey, SurfaceGraphicsFormat,
        SurfaceGraphicsPlacement, SurfaceGraphicsSource, SurfaceGraphicsTarget,
    },
};
use std::{cell::RefCell, rc::Rc};

/// One pane of two cells, `x` in the first, with one image the daemon sent.
struct Pane {
    painter: Rc<RefCell<TerminalPainter>>,
    images: Arc<SurfaceImages>,
    placement: SurfaceGraphicsPlacement,
    bg: u32,
}

impl Pane {
    /// A `width` x `height` image placed over the first cell.
    fn new(width: u32, height: u32) -> Self {
        let painter = Rc::new(RefCell::new(TerminalPainter::default()));
        painter
            .borrow_mut()
            .set_appearance(14., 20., Theme::default());
        let data = vec![255; width as usize * height as usize * 4];
        let key = SurfaceGraphicsAssetKey {
            source: SurfaceGraphicsSource::Terminal {
                target: SurfaceGraphicsTarget::Pane {
                    pane_id: "p1".into(),
                },
                image_id: 1,
            },
            image_width: width,
            image_height: height,
            format: SurfaceGraphicsFormat::Rgba,
            data_len: data.len() as u64,
            data_fingerprint: 1,
        };
        let asset = SurfaceGraphicsAsset {
            key: key.clone(),
            data,
        };
        Self {
            painter,
            images: Arc::new([asset].into_iter().collect()),
            placement: SurfaceGraphicsPlacement {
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
            },
            bg: 0,
        }
    }

    /// Paints one frame with `placements`; returns its steps. Background
    /// work does not run in between.
    fn draw(
        &self,
        cx: &mut VisualTestContext,
        placements: &[&SurfaceGraphicsPlacement],
    ) -> Vec<Step> {
        let mut painted = cell("x");
        painted.bg = self.bg;
        let mut blank = cell(" ");
        blank.bg = self.bg;
        let frame = FrameData {
            width: 2,
            height: 1,
            cells: vec![painted, blank],
            cursor: None,
            hyperlinks: vec![],
            graphics: vec![],
        };
        let placements = placements.iter().map(|p| (*p).clone()).collect::<Vec<_>>();
        let (painter, images) = (self.painter.clone(), self.images.clone());
        {
            let mut painter = painter.borrow_mut();
            painter.painted_images.clear();
            painter.painted_steps.clear();
        }
        cx.draw(Point::default(), size(px(800.), px(600.)), |_, _| {
            canvas(
                |_, _, _| (),
                move |_, _, window, cx| {
                    painter.borrow_mut().paint_frame(
                        &frame,
                        point(px(10.), px(10.)),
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
        self.painter.borrow().painted_steps.clone()
    }

    /// The images the last frame painted.
    fn images(&self) -> usize {
        self.painter.borrow().painted_images.len()
    }

    /// Paints until the image is decoded.
    fn decoded(&self, cx: &mut VisualTestContext) {
        self.draw(cx, &[&self.placement]);
        cx.run_until_parked();
        self.draw(cx, &[&self.placement]);
        assert_eq!(self.images(), 1, "decoded");
    }
}

/// herdr-app #1197: a PDF page at z=-1 was blank over coloured cells.
#[gpui::test]
fn issue_1197_an_image_below_the_text_shows_over_coloured_cells(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    // An explicit RGB background, then the theme's own.
    for (bg, shown) in [(0x0211_2233, 0x0011_2233), (0, Theme::default().background)] {
        let mut pane = Pane::new(1, 1);
        pane.bg = bg;
        // The protocol puts only what is below the second behind coloured
        // cells, so nothing here says where those go.
        for z in [-1, -1_073_741_824] {
            pane.placement.z = z;
            pane.decoded(cx);
            assert_eq!(
                pane.draw(cx, &[&pane.placement]),
                [Step::Background(shown), Step::Image(z), Step::Text(0)],
                "background {bg:#x}, z {z}"
            );
        }
        pane.placement.z = 0;
        assert_eq!(
            pane.draw(cx, &[&pane.placement]),
            [Step::Background(shown), Step::Text(0), Step::Image(0)],
            "background {bg:#x} above the text"
        );
    }
}

/// herdr-app #1099: a pasted image stayed on screen after `/clear`.
#[gpui::test]
fn issue_1099_an_image_goes_with_its_placement(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let pane = Pane::new(1, 1);
    pane.decoded(cx);
    // The bytes and the texture are still held; only the placement went.
    pane.draw(cx, &[]);
    assert_eq!(pane.images(), 0, "the image outlived its placement");
    pane.draw(cx, &[&pane.placement]);
    assert_eq!(pane.images(), 1, "placed again, painted once at once");
}

/// herdr-app #501: an image went blank while a program panned over it.
#[gpui::test]
fn issue_501_panning_an_image_never_blanks_it(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut pane = Pane::new(64, 8);
    pane.placement.source_width = 16;
    pane.decoded(cx);
    for step in 1..=30 {
        pane.placement.source_x = step;
        pane.placement.source_width = 16 + step % 3;
        pane.draw(cx, &[&pane.placement]);
        assert_eq!(pane.images(), 1, "blank at source x {step}");
    }
}

/// The first image's asset key with other bytes, and with another id when
/// the program deletes the old image and sends a new one.
fn version(pane: &Pane, image_id: u32, format: SurfaceGraphicsFormat, data: &[u8]) -> Pane {
    let mut key = pane.placement.asset.clone();
    key.source = SurfaceGraphicsSource::Terminal {
        target: SurfaceGraphicsTarget::Pane {
            pane_id: "p1".into(),
        },
        image_id,
    };
    key.format = format;
    key.data_len = data.len() as u64;
    key.data_fingerprint = data.iter().fold(7, |sum, byte| sum * 31 + u64::from(*byte));
    let asset = SurfaceGraphicsAsset {
        key: key.clone(),
        data: data.to_vec(),
    };
    Pane {
        painter: pane.painter.clone(),
        images: Arc::new([asset].into_iter().collect()),
        placement: SurfaceGraphicsPlacement {
            asset: key,
            ..pane.placement.clone()
        },
        bg: pane.bg,
    }
}

/// One frame of `pane`: where its images were painted and their pixels, as
/// the RGBA they were sent in.
fn frame(pane: &Pane, cx: &mut VisualTestContext) -> Vec<(i32, Bounds<Pixels>, [u8; 4])> {
    painted::take_images();
    pane.draw(cx, &[&pane.placement]);
    let painter = pane.painter.borrow();
    painter
        .painted_images
        .iter()
        .zip(painted::take_images())
        .map(|((z, bounds), pixel)| (*z, *bounds, [pixel[2], pixel[1], pixel[0], pixel[3]]))
        .collect()
}

const RGBA: SurfaceGraphicsFormat = SurfaceGraphicsFormat::Rgba;
const CELL: (f32, f32) = (10., 20.);

fn cells(x: u16, cols: u16) -> Bounds<Pixels> {
    Bounds::new(
        point(px(10. + f32::from(x) * CELL.0), px(10.)),
        size(px(f32::from(cols) * CELL.0), px(CELL.1)),
    )
}

/// herdr-app #1844: a delete and the next transmit in one update.
#[gpui::test]
fn issue_1844_a_replaced_picture_stays_until_the_next_is_ready(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let first = version(&Pane::new(1, 1), 1, RGBA, &[1, 2, 3, 255]);
    first.decoded(cx);
    let mut second = version(&first, 2, RGBA, &[4, 5, 6, 255]);
    second.placement.logical_placement_id = 9;
    let old = [(0, cells(0, 1), [1, 2, 3, 255])];
    assert_eq!(frame(&second, cx), old, "blank before the decode");
    assert_eq!(frame(&second, cx), old, "blank while it runs");
    cx.run_until_parked();
    assert_eq!(frame(&second, cx), [(0, cells(0, 1), [4, 5, 6, 255])]);
    // An empty scene is empty, and what follows it is not a replacement.
    second.draw(cx, &[]);
    assert_eq!(second.images(), 0);
    let third = version(&second, 3, RGBA, &[7, 8, 9, 255]);
    assert_eq!(frame(&third, cx), []);
}

/// herdr-app #1218: yazi's previews differ in size from one to the next, and
/// panes keep theirs apart.
#[gpui::test]
fn issue_1218_browsing_pictures_never_shows_an_empty_preview(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut previous = version(&Pane::new(1, 1), 1, RGBA, &[1, 1, 1, 255]);
    previous.decoded(cx);
    for step in 2..=30_u8 {
        let mut next = version(&previous, step.into(), RGBA, &[step, 1, 1, 255]);
        next.placement.cols = 1 + u32::from(step % 2);
        let old = previous.placement.cols as u16;
        assert_eq!(
            frame(&next, cx),
            [(0, cells(0, old), [step - 1, 1, 1, 255])],
            "picture {step}: the old one, undistorted"
        );
        cx.run_until_parked();
        let new = next.placement.cols as u16;
        assert_eq!(frame(&next, cx), [(0, cells(0, new), [step, 1, 1, 255])]);
        previous = next;
    }
    // Another pane's picture at the same cell replaces nothing.
    let mut other = version(&previous, 1, RGBA, &[90, 1, 1, 255]);
    let source = SurfaceGraphicsSource::Terminal {
        target: SurfaceGraphicsTarget::Pane {
            pane_id: "p2".into(),
        },
        image_id: 1,
    };
    let mut key = other.placement.asset.clone();
    key.source = source;
    other.placement.asset = key.clone();
    other.images = Arc::new(
        [SurfaceGraphicsAsset {
            key,
            data: vec![90, 1, 1, 255],
        }]
        .into_iter()
        .collect(),
    );
    assert_eq!(frame(&other, cx), []);
}

/// herdr-app #1830: an update that cannot be decoded.
#[gpui::test]
fn issue_1830_a_broken_update_leaves_the_picture_in_place(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let mut first = version(&Pane::new(1, 1), 1, RGBA, &[1, 2, 3, 255]);
    first.placement.z = 5;
    first.decoded(cx);
    let broken = version(&first, 1, SurfaceGraphicsFormat::Png, b"nope");
    let old = [(5, cells(0, 1), [1, 2, 3, 255])];
    assert_eq!(frame(&broken, cx), old, "while it decodes");
    cx.run_until_parked();
    assert_eq!(frame(&broken, cx), old, "after it failed");
    // Bytes the client refused never arrive at all.
    let mut missing = version(&first, 1, RGBA, &[9, 9, 9, 255]);
    missing.images = Arc::default();
    assert_eq!(frame(&missing, cx), old);
    // A later good one takes its place.
    let good = version(&first, 1, RGBA, &[4, 5, 6, 255]);
    frame(&good, cx);
    cx.run_until_parked();
    assert_eq!(frame(&good, cx), [(5, cells(0, 1), [4, 5, 6, 255])]);
    // Another picture that is broken, in the very same cells: a viewer that
    // moved on must not go on showing the one before.
    let next = version(&good, 2, SurfaceGraphicsFormat::Png, b"next");
    assert_eq!(frame(&next, cx).len(), 1, "while it decodes");
    cx.run_until_parked();
    assert_eq!(frame(&next, cx), []);
    // A broken picture of another shape is not a version of this one.
    let mut other = version(&good, 2, SurfaceGraphicsFormat::Png, b"nah!");
    other.placement.cols = 2;
    frame(&other, cx);
    cx.run_until_parked();
    assert_eq!(frame(&other, cx), []);
}

/// herdr-app #1689: a simulator's screen, faster than it can be decoded.
#[gpui::test]
fn issue_1689_a_picture_that_keeps_changing_keeps_showing(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let start = version(&Pane::new(1, 1), 1, RGBA, &[1, 0, 0, 255]);
    start.decoded(cx);
    let mut last = 1;
    // Each picture is replaced before the decode it started has landed.
    for step in 2..=40_u8 {
        let next = version(&start, 1, RGBA, &[step, 0, 0, 255]);
        let shown = frame(&next, cx);
        assert_eq!(shown.len(), 1, "blank at picture {step}");
        let pixel = shown[0].2[0];
        assert!(pixel >= last, "picture {pixel} after {last}");
        assert!(step - pixel <= 3, "picture {pixel} at {step}: it froze");
        last = pixel;
        if step % 2 == 0 {
            cx.run_until_parked();
        }
    }
    cx.run_until_parked();
    let newest = version(&start, 1, RGBA, &[40, 0, 0, 255]);
    frame(&newest, cx);
    cx.run_until_parked();
    assert_eq!(frame(&newest, cx)[0].2, [40, 0, 0, 255]);
    // The pictures it replaced are not kept for ever.
    let mut painter = newest.painter.borrow_mut();
    let later = Instant::now() + Duration::from_secs(60);
    for _ in 0..3 {
        painter.images.begin_frame();
    }
    assert!(!painter.images.begin(later).is_empty());
    assert_eq!(painter.images.kept(), (0, 0));
}

/// Another server run's picture is not shown for this one's.
#[gpui::test]
fn a_restarted_server_starts_without_the_old_pictures(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let first = version(&Pane::new(1, 1), 1, RGBA, &[1, 2, 3, 255]);
    first.painter.borrow_mut().set_boot("one");
    first.decoded(cx);
    let second = version(&first, 1, RGBA, &[4, 5, 6, 255]);
    second.painter.borrow_mut().set_boot("one");
    assert_eq!(frame(&second, cx).len(), 1);
    second.painter.borrow_mut().set_boot("two");
    let third = version(&first, 1, RGBA, &[7, 8, 9, 255]);
    assert_eq!(frame(&third, cx), []);
}
