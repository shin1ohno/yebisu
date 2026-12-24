//! The finder's text line. Drawing, the caret and the bounds the input
//! method asks for all come from one shaped line, so that its candidates
//! stand under the letters they belong to.
use crate::{
    input::Input,
    shell::style::{color, text},
};
use gpui::{
    App, Bounds, Pixels, Point, ShapedLine, SharedString, TextAlign, TextRun, UnderlineStyle,
    Window, fill, font, point, px, rgb, size,
};
use std::ops::Range;

/// The height of the text line and its caret.
pub(crate) const HEIGHT: f32 = 24.;
const CARET: f32 = 2.;
const SIZE: f32 = text::PAGE_TITLE - 2.;

fn run(len: usize, ink: u32, marked: bool) -> TextRun {
    TextRun {
        len,
        font: font(".SystemUIFont"),
        color: rgb(ink).into(),
        background_color: None,
        underline: marked.then(|| UnderlineStyle {
            thickness: px(1.),
            color: Some(rgb(color::ACCENT).into()),
            wavy: false,
        }),
        strikethrough: None,
    }
}

/// `input` as one line, the uncommitted part underlined.
fn shape(input: &Input, window: &Window) -> ShapedLine {
    let text: SharedString = input.text.clone().into();
    let marked = input
        .marked
        .as_ref()
        .map_or(0..0, |span| input.byte(span.start)..input.byte(span.end));
    let runs: Vec<TextRun> = [
        (marked.start, false),
        (marked.len(), true),
        (text.len() - marked.end, false),
    ]
    .into_iter()
    .filter(|(len, _)| *len > 0)
    .map(|(len, marked)| run(len, color::TEXT, marked))
    .collect();
    window.text_system().shape_line(text, px(SIZE), &runs, None)
}

/// Where the line starts: a line longer than the field shows its end.
fn origin(line: &ShapedLine, field: Bounds<Pixels>) -> Point<Pixels> {
    let past = (line.width + px(CARET) - field.size.width).max(px(0.));
    point(field.origin.x - past, field.origin.y)
}

/// The bounds of a UTF-16 range, for the caret and the input method.
pub(crate) fn bounds_for(
    input: &Input,
    range: Range<usize>,
    field: Bounds<Pixels>,
    window: &Window,
) -> Bounds<Pixels> {
    let line = shape(input, window);
    let origin = origin(&line, field);
    let x = |at: usize| line.x_for_index(input.byte(at));
    let (from, to) = (x(range.start), x(range.end.max(range.start)));
    Bounds::new(
        point(origin.x + from, origin.y),
        size((to - from).max(px(CARET)), px(HEIGHT)),
    )
}

/// The UTF-16 offset nearest to a point.
pub(crate) fn index_at(
    input: &Input,
    at: Point<Pixels>,
    field: Bounds<Pixels>,
    window: &Window,
) -> usize {
    let line = shape(input, window);
    let byte = line.closest_index_for_x(at.x - origin(&line, field).x);
    let head = input.text.get(..byte).unwrap_or(&input.text);
    head.encode_utf16().count()
}

/// Draws the words, the uncommitted ones underlined, and the caret.
pub(crate) fn paint(
    input: &Input,
    placeholder: &str,
    field: Bounds<Pixels>,
    window: &mut Window,
    cx: &mut App,
) {
    let mask = gpui::ContentMask { bounds: field };
    window.with_content_mask(Some(mask), |window| {
        let line = if input.text.is_empty() {
            let runs = [run(placeholder.len(), color::MUTED, false)];
            let text = placeholder.to_owned().into();
            window.text_system().shape_line(text, px(SIZE), &runs, None)
        } else {
            shape(input, window)
        };
        let at = if input.text.is_empty() {
            // Clear of the caret.
            field.origin + point(px(2. * CARET), px(0.))
        } else {
            origin(&line, field)
        };
        if let Err(error) = line.paint(at, px(HEIGHT), TextAlign::Left, None, window, cx) {
            tracing::warn!(%error, category = "glyph_paint", "finder text");
        }
        let end = input.selected.end;
        let mut caret = bounds_for(input, end..end, field, window);
        caret.size.width = px(CARET);
        window.paint_quad(fill(caret, rgb(color::ACCENT)));
    });
}
