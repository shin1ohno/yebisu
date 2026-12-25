//! The glyphs handed to GPUI, whose test text system draws none of them.
use gpui::Pixels;
use std::cell::RefCell;

/// A glyph's x in window points, and whether it took the color-emoji path.
pub(in crate::upstream::terminal_painter) type Glyph = (Pixels, bool);

thread_local! {
    static IMAGES: RefCell<Vec<Vec<u8>>> = const { RefCell::new(Vec::new()) };
    static GLYPHS: RefCell<Vec<Glyph>> = const { RefCell::new(Vec::new()) };
}

pub(in crate::upstream::terminal_painter) fn record(x: Pixels, emoji: bool) {
    GLYPHS.with_borrow_mut(|glyphs| glyphs.push((x, emoji)));
}

/// Every glyph painted on this thread since the last take, in paint order.
pub(super) fn take() -> Vec<Glyph> {
    GLYPHS.take()
}

/// How many glyphs any painter of this thread painted since the last take.
pub(crate) fn count() -> usize {
    take().len()
}

pub(in crate::upstream::terminal_painter) fn image(texture: &gpui::RenderImage) {
    let pixel = texture.as_bytes(0).unwrap_or_default().iter().take(4);
    IMAGES.with_borrow_mut(|images| images.push(pixel.copied().collect()));
}

/// The first pixel, as BGRA, of every image painted on this thread since the
/// last take, in paint order.
pub(super) fn take_images() -> Vec<Vec<u8>> {
    IMAGES.take()
}
