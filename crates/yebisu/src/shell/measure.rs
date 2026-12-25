//! The room text takes, from the text system that draws it.
//!
//! Answers stand only beside a question that is shown whole, so whether it
//! fits must not depend on how wide a letter is on average.
use super::text_size::drawn;
use crate::settings_pages::fonts::TERMINAL_FAMILY;
use gpui::{Font, FontWeight, Hsla, SharedString, TextRun, Window, WindowTextSystem, px};
use std::{
    cell::RefCell,
    rc::{Rc, Weak},
};

thread_local! {
    /// The app has one window. Its root sets this before it builds a frame.
    static TEXT: RefCell<Option<(Weak<WindowTextSystem>, Font)>> = const { RefCell::new(None) };
}

/// Notes what draws the text of the frame about to be built.
pub(crate) fn begin(window: &Window) {
    let system = Rc::downgrade(window.text_system());
    TEXT.set(Some((system, window.text_style().font())));
}

/// What text is drawn with.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Face {
    Words(FontWeight),
    Terminal(FontWeight),
}

impl Face {
    /// About how wide a character is, as a part of its size.
    fn advance(self, c: char) -> f32 {
        match (self, c.is_ascii()) {
            (Self::Words(_), true) => 0.57,
            (Self::Terminal(_), true) => 0.6,
            (Self::Words(_), false) => 1.,
            (Self::Terminal(_), false) => 1.2,
        }
    }
}

/// The width `text` takes in one row, and its rows when `room` is given.
fn shaped(text: &str, points: f32, face: Face, room: Option<f32>) -> Option<(f32, usize)> {
    let (system, mut font) = TEXT.with_borrow(Clone::clone)?;
    let system = system.upgrade()?;
    match face {
        Face::Words(weight) => font.weight = weight,
        Face::Terminal(weight) => {
            font.weight = weight;
            font.family = TERMINAL_FAMILY.into();
        }
    }
    let text = SharedString::new(text);
    let run = TextRun {
        len: text.len(),
        font,
        color: Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    let lines = system.shape_text(text, drawn(points), &[run], room.map(px), None);
    let lines = lines.ok()?;
    let width = lines.iter().map(|line| f32::from(line.width()));
    let rows = lines.iter().map(|line| line.wrap_boundaries().len() + 1);
    Some((width.fold(0., f32::max).ceil(), rows.sum()))
}

/// The width of `text` in one row; an estimate while there is no window.
pub(crate) fn width(text: &str, points: f32, face: Face) -> f32 {
    shaped(text, points, face, None).map_or_else(
        || text.chars().map(|c| face.advance(c)).sum::<f32>() * points,
        |(width, _)| width,
    )
}

/// The rows of `text` in `room` points, broken as it will be drawn.
pub(crate) fn rows(text: &str, points: f32, face: Face, room: f32) -> usize {
    // A box may end a fraction of a point earlier.
    let room = (room - 1.).max(1.);
    shaped(text, points, face, Some(room)).map_or_else(
        // Words that move to the next row leave some of the last one free.
        || (width(text, points, face) * 1.08 / room).ceil().max(1.) as usize,
        |(_, rows)| rows,
    )
}

#[cfg(test)]
#[path = "measure_tests.rs"]
mod tests;
