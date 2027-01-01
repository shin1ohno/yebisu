//! The recorded screen, scaled to the window. It has its own painter, for the
//! painter forgets its glyphs whenever the size changes, and its own size: a
//! recording is as wide as its terminal was, not as this iPad is.
use crate::{
    app::Smoke,
    recordings::play::Picture,
    terminal_painter::{Ground, Highlight, TerminalPainter, Tint},
    theme::Theme,
};
use gpui::{
    AnyElement, Bounds, ContentMask, Context, Font, Pixels, Point, Role, Size, Window, canvas, div,
    font, point, prelude::*, px, size,
};
use std::sync::Arc;

/// The size at which a font is measured once for all.
const MEASURED: f32 = 16.;
/// Sizes are whole steps, so that a window that changes its size by a point
/// does not shape every glyph anew.
const STEP: f32 = 0.25;
/// A small terminal is not blown up past this.
const LARGEST: f32 = 18.;
const SMALLEST: f32 = 1.;
/// Text below this is a picture of text.
pub(super) const LEGIBLE: f32 = 9.;

/// How a recorded screen fills the window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) enum Zoom {
    /// All of it, when it can be read then. An agent without a viewer runs at
    /// 200 by 120, and all of that on an iPad is 5 pt text: it is enlarged.
    #[default]
    Auto,
    Whole,
    /// Large enough to read; the rest is a pan away.
    Legible,
}

impl Zoom {
    pub(super) fn enlarges(self, whole: Fit) -> bool {
        match self {
            Self::Auto => whole.font < LEGIBLE,
            Self::Whole => false,
            Self::Legible => true,
        }
    }
}

/// A font's proportions: the width of a cell and the height of a line, for
/// each point of its size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Face {
    pub(super) width: f32,
    pub(super) line: f32,
}

/// A screen as it is drawn.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Fit {
    pub(super) font: f32,
    pub(super) cell: f32,
    pub(super) line: f32,
}

impl Fit {
    /// The largest size at which `cols` by `rows` cells are inside `area`.
    pub(super) fn whole(face: Face, cols: u16, rows: u16, area: Size<Pixels>) -> Self {
        let wide = f32::from(area.width) / (f32::from(cols.max(1)) * face.width);
        let high = f32::from(area.height) / (f32::from(rows.max(1)) * face.line);
        let font = (wide.min(high) / STEP).floor() * STEP;
        Self::at(face, font.clamp(SMALLEST, LARGEST))
    }

    /// Large enough to read, and as wide as the window when that is.
    pub(super) fn legible(face: Face, cols: u16, own: f32, area: Size<Pixels>) -> Self {
        let wide = f32::from(area.width) / (f32::from(cols.max(1)) * face.width);
        let font = (wide.min(own.max(LEGIBLE)) / STEP).floor() * STEP;
        Self::at(face, font.max(LEGIBLE))
    }

    pub(super) fn at(face: Face, font: f32) -> Self {
        Self {
            font,
            cell: font * face.width,
            line: font * face.line,
        }
    }

    pub(super) fn size(self, cols: u16, rows: u16) -> Size<Pixels> {
        size(
            px(self.cell * f32::from(cols)),
            px(self.line * f32::from(rows)),
        )
    }
}

/// Draws one recorded screen. Kept beside the views, so that its glyphs
/// survive from one recording to the next.
#[derive(Default)]
pub(crate) struct Stage {
    painter: TerminalPainter,
    face: Option<(Font, Face)>,
}

impl Stage {
    /// The proportions of `font` in the terminal's own line height.
    fn face(&mut self, font: &Font, line: f32, window: &Window, cx: &mut gpui::App) -> Face {
        if let Some((known, face)) = &self.face
            && known == font
            && face.line == line
        {
            return *face;
        }
        self.painter
            .set_appearance(MEASURED, MEASURED * line, Theme::default());
        let width = self.painter.cell_width(font, window, cx) / MEASURED;
        let face = Face {
            width: if width > 0. { width } else { 0.6 },
            line,
        };
        self.face = Some((font.clone(), face));
        face
    }
}

impl Smoke {
    /// The screen of `picture` in `area`, whole or enlarged.
    pub(super) fn recorded_screen(
        &mut self,
        picture: &Arc<Picture>,
        area: Size<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let face = font(self.terminal.font.family.clone());
        let (size_now, line_now) = self.terminal_font_setting(window);
        let ratio = (line_now / size_now.max(1.)).clamp(1., 2.);
        let (cols, rows) = (picture.frame.width, picture.frame.height);
        let measured = self.shell.night.stage.face(&face, ratio, window, cx);
        let whole = Fit::whole(measured, cols, rows, area);
        let Some(player) = self.shell.night.player() else {
            return div().into_any_element();
        };
        let enlarged = player.zoom.enlarges(whole);
        player.enlarged.set(enlarged);
        let fit = if enlarged {
            let legible = Fit::legible(measured, cols, size_now, area);
            // Touching a small terminal's screen still does something.
            if legible.font > whole.font {
                legible
            } else {
                Fit::at(measured, whole.font * 1.5)
            }
        } else {
            whole
        };
        let extent = fit.size(cols, rows);
        if enlarged {
            let start = reveal(picture, fit, area);
            // While it plays, the screen follows what the program writes.
            let lost =
                picture.playing.is_some() && !sees_cursor(picture, fit, area, player.pan.offset());
            if lost || player.revealed.get() != Some(picture.generation) {
                player.revealed.set(Some(picture.generation));
                player.pan.set_offset(start);
            }
        }
        let pan = player.pan.clone();
        let found = newest(picture, player.quote().as_deref().unwrap_or_default());
        let entity = cx.entity();
        let shown = Arc::clone(picture);
        let painted = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                entity.update(cx, |this, cx| {
                    let theme = Theme::from_palette(this.local_theme);
                    this.shell
                        .night
                        .stage
                        .paint(&shown, found, fit, theme, &face, bounds, window, cx);
                });
            },
        )
        .w(extent.width)
        .h(extent.height)
        .flex_none();
        div()
            .id("night-stage")
            .debug_selector(|| "night-stage".into())
            .role(Role::Image)
            .aria_label("The recorded screen")
            .size_full()
            .overflow_scroll()
            .track_scroll(&pan)
            .child(
                div()
                    .min_w(area.width)
                    .min_h(area.height)
                    .w(extent.width.max(area.width))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(painted),
            )
            .on_click(cx.listener(|this, _, _, cx| {
                this.with_player(cx, super::player::PlayerView::toggle_zoom);
            }))
            .into_any_element()
    }
}

/// Whether the cursor's row is on the part of the screen that `pan` shows.
fn sees_cursor(picture: &Picture, fit: Fit, area: Size<Pixels>, pan: Point<Pixels>) -> bool {
    picture.frame.cursor.as_ref().is_none_or(|cursor| {
        let top = px(f32::from(cursor.y) * fit.line) + pan.y;
        top >= px(0.) && top + px(fit.line) <= area.height
    })
}

/// The words may stand on the screen many times. The place that was opened is
/// the moment its line appeared, so the lowest ones are meant: the first of
/// their marks, for words that go over several rows.
pub(super) fn newest(picture: &Picture, quote: &str) -> usize {
    let mut left = quote.chars().filter(|c| !c.is_whitespace()).count();
    let width = usize::from(picture.frame.width);
    for (index, mark) in picture.marks.iter().enumerate().rev() {
        let row = usize::from(mark.row) * width;
        let cells = row + usize::from(mark.columns.start)..row + usize::from(mark.columns.end);
        let shown = picture.frame.cells.get(cells).map_or(0, |cells| {
            let words = cells.iter().filter(|cell| !cell.symbol.trim().is_empty());
            words.count()
        });
        if shown >= left {
            return index;
        }
        left -= shown;
    }
    0
}

/// Where an enlarged screen starts: at the marked words, else at the cursor,
/// for that is where a program writes.
pub(super) fn reveal(picture: &Picture, fit: Fit, area: Size<Pixels>) -> Point<Pixels> {
    let (column, row) = match (picture.marks.last(), &picture.frame.cursor) {
        (Some(mark), _) => (mark.columns.start, mark.row),
        (None, Some(cursor)) => (cursor.x, cursor.y),
        (None, None) => (0, picture.frame.height),
    };
    let extent = fit.size(picture.frame.width, picture.frame.height);
    let start = |place: f32, shown: f32, whole: f32| {
        // A third of the way in, so that what came before is there too.
        (shown / 3. - place).clamp((shown - whole).min(0.), 0.)
    };
    point(
        px(start(
            f32::from(column) * fit.cell,
            area.width.into(),
            extent.width.into(),
        )),
        px(start(
            f32::from(row) * fit.line,
            area.height.into(),
            extent.height.into(),
        )),
    )
}

impl Stage {
    #[allow(clippy::too_many_arguments)]
    fn paint(
        &mut self,
        picture: &Picture,
        found: usize,
        fit: Fit,
        theme: Theme,
        face: &Font,
        bounds: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut gpui::App,
    ) {
        self.painter.set_appearance(fit.font, fit.line, theme);
        let marks: Vec<Highlight> = picture
            .marks
            .iter()
            .enumerate()
            .map(|(index, mark)| Highlight {
                row: mark.row,
                columns: mark.columns.clone(),
                tint: if index >= found {
                    Tint::CurrentMatch
                } else {
                    Tint::Match
                },
            })
            .collect();
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.painter.paint_frame(
                &picture.frame,
                bounds.origin,
                None,
                Ground::Opaque,
                fit.cell,
                face,
                &marks,
                &[],
                None,
                None,
                window,
                cx,
            );
        });
    }
}

#[cfg(test)]
#[path = "stage_tests.rs"]
mod tests;
