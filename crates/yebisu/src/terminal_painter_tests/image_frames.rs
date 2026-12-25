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
