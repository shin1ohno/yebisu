//! The glyphs handed to GPUI, whose test text system draws none of them.
use gpui::Pixels;
use std::cell::RefCell;

/// A glyph's x in window points, and whether it took the color-emoji path.
pub(in crate::upstream::terminal_painter) type Glyph = (Pixels, bool);

thread_local! {
    static GLYPHS: RefCell<Vec<Glyph>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::upstream::terminal_painter) fn record(x: Pixels, emoji: bool) {
    GLYPHS.with_borrow_mut(|glyphs| glyphs.push((x, emoji)));
}

/// Every glyph painted on this thread since the last take, in paint order.
pub(super) fn take() -> Vec<Glyph> {
    GLYPHS.take()
}
