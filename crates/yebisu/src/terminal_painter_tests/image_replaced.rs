//! Pictures that follow each other at one place, and one picture sent as a
//! strip per row: herdr-app #22, #661 and #985.
use super::*;
use sheprd_client::{
    SurfaceImages,
    protocol::{
        SurfaceGraphicsAsset, SurfaceGraphicsAssetKey, SurfaceGraphicsFormat,
        SurfaceGraphicsPlacement, SurfaceGraphicsSource, SurfaceGraphicsTarget,
    },
};
use std::{cell::RefCell, rc::Rc};

impl TerminalPainter {
    /// The textures kept, for a check of GPUI's atlas.
    pub(crate) fn kept_textures(&self) -> Vec<Arc<RenderImage>> {
        self.images.ready_textures()
    }
}

/// An opaque image `id` of pane `p1`, all of one shade.
pub(crate) fn picture(id: u32, width: u32, height: u32) -> SurfaceGraphicsAsset {
    let data = vec![id as u8 | 0x80; width as usize * height as usize * 4];
    SurfaceGraphicsAsset {
        key: SurfaceGraphicsAssetKey {
            source: SurfaceGraphicsSource::Terminal {
                target: SurfaceGraphicsTarget::Pane {
                    pane_id: "p1".into(),
                },
                image_id: id,
            },
            image_width: width,
            image_height: height,
            format: SurfaceGraphicsFormat::Rgba,
            data_len: data.len() as u64,
            data_fingerprint: u64::from(id),
        },
        data,
    }
}

/// The whole of `asset` over `cols` x `rows` cells at the grid's first cell.
pub(crate) fn placed(
    asset: &SurfaceGraphicsAsset,
    cols: u32,
    rows: u32,
) -> SurfaceGraphicsPlacement {
    SurfaceGraphicsPlacement {
        asset: asset.key.clone(),
        logical_placement_id: 1,
        x: 0,
        y: 0,
        cols,
        rows,
        source_x: 0,
        source_y: 0,
        source_width: 0,
        source_height: 0,
        x_offset: 0,
        y_offset: 0,
        z: 0,
        scrollback_offset: 0,
    }
}

/// A pane of 3 x 1 cells, unless its size is changed.
struct Pane {
    painter: Rc<RefCell<TerminalPainter>>,
    cells: (u16, u16),
    cell: (f32, f32),
}

impl Pane {
    fn new() -> Self {
        Self {
            painter: Rc::default(),
            cells: (3, 1),
            cell: (10., 20.),
        }
    }

    /// Paints one window frame. Background work does not run in it.
    fn draw(
        &self,
        cx: &mut VisualTestContext,
        images: &Arc<SurfaceImages>,
        placements: &[SurfaceGraphicsPlacement],
    ) -> Vec<Bounds<Pixels>> {
        let frame = FrameData {
            width: self.cells.0,
            height: self.cells.1,
            cells: vec![cell(" "); usize::from(self.cells.0) * usize::from(self.cells.1)],
            cursor: None,
            hyperlinks: vec![],
            graphics: vec![],
        };
        let (painter, images) = (self.painter.clone(), images.clone());
        let (placements, (width, height)) = (placements.to_vec(), self.cell);
        painter.borrow_mut().painted_images.clear();
        cx.draw(Point::default(), size(px(4000.), px(4000.)), |_, _| {
            canvas(
                |_, _, _| (),
                move |bounds, _, window, cx| {
                    let mut painter = painter.borrow_mut();
                    painter.set_appearance(14., height, Theme::default());
                    painter.paint_frame(
                        &frame,
                        bounds.origin,
                        None,
                        Ground::Opaque,
                        width,
                        &font("Menlo"),
                        &[],
                        &[],
                        None,
                        Some(PlacedImages {
                            placements: &placements,
                            images: &images,
                            ready: &[],
                            target: ImageTarget::Main,
                        }),
                        window,
                        cx,
                    );
                },
            )
            .size_full()
        });
        let painter = self.painter.borrow();
        painter.painted_images.iter().map(|(_, at)| *at).collect()
    }
}

fn set(assets: &[&SurfaceGraphicsAsset]) -> Arc<SurfaceImages> {
    Arc::new(assets.iter().map(|asset| (*asset).clone()).collect())
}

/// A program redrew its screen and sent its screenshot again under a new id.
#[gpui::test]
fn issue_661_a_picture_sent_again_never_leaves_an_empty_place(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let pane = Pane::new();
    let (first, second, broken) = (picture(1, 1, 1), picture(2, 2, 2), {
        let mut broken = picture(3, 1, 1);
        broken.key.format = SurfaceGraphicsFormat::Png;
        broken
    });
    let at = [Bounds::new(Point::default(), size(px(10.), px(20.)))];
    let shown = |pane: &Pane| -> Vec<_> { pane.painter.borrow().kept_textures() };

    let (one, place) = (set(&[&first]), [placed(&first, 1, 1)]);
    assert!(pane.draw(cx, &one, &place).is_empty(), "nothing before it");
    cx.run_until_parked();
    assert_eq!(pane.draw(cx, &one, &place), at);
    let old = shown(&pane);

    // The daemon dropped the first image with the frame that brought the next.
    let (two, place) = (set(&[&second]), [placed(&second, 1, 1)]);
    for frame in 0..3 {
        assert_eq!(pane.draw(cx, &two, &place), at, "blank in frame {frame}");
        assert_eq!(shown(&pane)[0].id, old[0].id, "the old picture");
    }
    cx.run_until_parked();
    assert_eq!(pane.draw(cx, &two, &place), at);
    let new = shown(&pane);
    assert_eq!(new.len(), 1, "the old picture went");
    assert_ne!(new[0].id, old[0].id, "the new picture is shown");

    // One that cannot be decoded does not leave the old one for good.
    let (three, place) = (set(&[&broken]), [placed(&broken, 1, 1)]);
    assert_eq!(pane.draw(cx, &three, &place), at);
    cx.run_until_parked();
    assert!(pane.draw(cx, &three, &place).is_empty());

    // Nor does a picture stand in for one somewhere else.
    pane.draw(cx, &one, &[placed(&first, 1, 1)]);
    cx.run_until_parked();
    pane.draw(cx, &one, &[placed(&first, 1, 1)]);
    let mut elsewhere = placed(&second, 1, 1);
    elsewhere.x = 1;
    assert!(pane.draw(cx, &two, &[elsewhere]).is_empty());
}

/// A picture on a screen at rest for minutes is still there afterwards.
#[gpui::test]
fn issue_661_a_picture_survives_a_quiet_screen(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let pane = Pane::new();
    let first = picture(1, 1, 1);
    let (one, place) = (set(&[&first]), [placed(&first, 1, 1)]);
    pane.draw(cx, &one, &place);
    cx.run_until_parked();
    assert_eq!(pane.draw(cx, &one, &place).len(), 1);
    let mut painter = pane.painter.borrow_mut();
    let later = Instant::now() + Duration::from_secs(3_600);
    assert!(painter.images.begin(later).is_empty(), "given up as idle");
    assert_eq!(painter.kept_textures().len(), 1);
}

/// A program that redraws one picture all the time.
#[gpui::test]
fn issue_22_replaced_pictures_leave_the_graphics_memory(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let pane = Pane::new();
    let mut seen = Vec::<Arc<RenderImage>>::new();
    let resident = |cx: &mut VisualTestContext, seen: &[Arc<RenderImage>]| -> Vec<bool> {
        cx.update(|window, _| {
            seen.iter()
                .map(|image| window.has_image_atlas_entry(image))
                .collect()
        })
    };
    for id in 1..=40 {
        let next = picture(id, 8, 8);
        let (images, place) = (set(&[&next]), [placed(&next, 1, 1)]);
        pane.draw(cx, &images, &place);
        cx.run_until_parked();
        assert_eq!(pane.draw(cx, &images, &place).len(), 1);
        for texture in pane.painter.borrow().kept_textures() {
            if seen.iter().all(|known| known.id != texture.id) {
                seen.push(texture);
            }
        }
        // The last one is on screen and no other, at every step.
        let held = resident(cx, &seen);
        assert_eq!(held.len(), id as usize);
        assert_eq!(held.iter().filter(|held| **held).count(), 1, "{held:?}");
        assert_eq!(held.last(), Some(&true));
    }
    // The terminal has no frame any more.
    let painter = pane.painter.clone();
    cx.draw(Point::default(), size(px(10.), px(10.)), |_, _| {
        canvas(
            |_, _, _| (),
            move |_, _, window, _| painter.borrow_mut().release_images(window),
        )
        .size_full()
    });
    assert_eq!(resident(cx, &seen), [false; 40]);
}

/// Pictures in kitty placeholder cells arrive as one placement per row.
#[gpui::test]
fn issue_985_strips_of_one_picture_meet_on_the_same_pixel(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let scale = cx.update(|window, _| window.scale_factor());
    assert_eq!(scale, 2., "the iPad's pixels");
    // Compact density at 47 pt and at 25 pt, and a column of odd cells.
    for (cell, rows) in [
        ((7.8, 66.583_336), 30),
        ((7.8, 35.416_668), 60),
        ((9.033_334, 21.250_002), 150),
    ] {
        let pane = Pane {
            cells: (134, rows),
            cell,
            ..Pane::new()
        };
        let image = picture(1, 200, 5 * u32::from(rows));
        let images = set(&[&image]);
        let strips = (0..rows)
            .map(|y| SurfaceGraphicsPlacement {
                y,
                source_y: u32::from(y) * 5,
                source_height: 5,
                ..placed(&image, 134, 1)
            })
            .collect::<Vec<_>>();
        pane.draw(cx, &images, &strips);
        cx.run_until_parked();
        let drawn = pane.draw(cx, &images, &strips);
        assert_eq!(drawn.len(), usize::from(rows));
        // As GPUI rounds an edge: the half pixel goes down.
        let pixel = |edge: Pixels| (f32::from(edge) * scale - 0.5).ceil();
        for (y, pair) in drawn.windows(2).enumerate() {
            assert_eq!(
                pixel(pair[0].bottom()),
                pixel(pair[1].top()),
                "between rows {y} and {} of {cell:?}",
                y + 1
            );
        }
    }
}

/// herdr-app #1166: neither a picture on screen, nor the one held in its place
/// while the next decodes, nor a strip shows once terminal text is hidden.
#[gpui::test]
fn issue_1166_hiding_text_takes_held_pictures_and_strips_away(cx: &mut TestAppContext) {
    let (_, cx) = cx.add_window_view(|_, _| Empty);
    let pane = Pane::new();
    let hide = |text_hidden| {
        let look = crate::settings::terminal_look::TerminalLook {
            text_hidden,
            ..Default::default()
        };
        pane.painter.borrow_mut().set_look(look, true);
    };
    let (old, new) = (picture(1, 30, 20), picture(2, 30, 20));
    let first = set(&[&old]);
    pane.draw(cx, &first, &[placed(&old, 3, 1)]);
    cx.run_until_parked();
    assert_eq!(pane.draw(cx, &first, &[placed(&old, 3, 1)]).len(), 1);
    let both = set(&[&old, &new]);
    assert_eq!(pane.draw(cx, &both, &[placed(&new, 3, 1)]).len(), 1, "held");
    hide(true);
    assert_eq!(pane.draw(cx, &both, &[placed(&new, 3, 1)]), []);
    cx.run_until_parked();
    assert_eq!(pane.draw(cx, &both, &[placed(&new, 3, 1)]), []);
    let strips: Vec<_> = (0..3)
        .map(|x| SurfaceGraphicsPlacement {
            x,
            logical_placement_id: x as u32 + 1,
            ..placed(&new, 1, 1)
        })
        .collect();
    assert_eq!(pane.draw(cx, &both, &strips), []);
    hide(false);
    assert_eq!(pane.draw(cx, &both, &[placed(&new, 3, 1)]).len(), 1, "back");
}
