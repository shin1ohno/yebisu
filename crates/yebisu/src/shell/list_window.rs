//! Builds only the rows of a long list that can be seen. A list of hundreds
//! of rows would otherwise make every frame, and every frame of a scroll,
//! build and lay out all of them (issues 212, 512 and 1240).
//!
//! The list stays an ordinary scrolling container: the rows out of sight are
//! one empty box as tall as they are, so its length, offset, indicator and
//! `set_offset` are the same. Rows give their height before they are built;
//! one whose height is only a guess is off by less than [`OVERSCAN`].
use gpui::{AnyElement, ScrollHandle, div, prelude::*, px};

/// How far above and below the visible part rows are built, in points: four
/// of the lowest rows, for what stands above the first row and is not
/// counted, and for a scroll that ends between two frames.
pub(crate) const OVERSCAN: f32 = 176.;

#[cfg(test)]
thread_local! {
    /// The rows built on this thread.
    pub(crate) static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The part of a list that is on screen.
#[derive(Clone, Copy, Debug)]
pub(crate) struct ListView {
    scrolled: f32,
    height: f32,
}

impl ListView {
    /// The part `handle`'s list shows. `height` is the most it can have in
    /// this frame: the handle knows only the last one, which is none at
    /// first and too small after the window grew.
    pub(crate) fn new(handle: &ScrollHandle, height: f32) -> Self {
        Self {
            scrolled: -f32::from(handle.offset().y),
            height,
        }
    }
}

/// The children of a list, taken from the top.
pub(crate) struct ListWindow {
    top: f32,
    bottom: f32,
    /// Where the next row begins.
    at: f32,
    /// The rows left out since the last child.
    skipped: f32,
    /// What the list puts between two children.
    gap: f32,
    children: Vec<AnyElement>,
}

impl ListWindow {
    /// `length` is the height of all rows together. A list that became
    /// shorter than its offset shows its end, as GPUI then scrolls it there.
    pub(crate) fn new(view: ListView, length: f32) -> Self {
        let end = (length - view.height).max(0.);
        Self {
            top: view.scrolled.clamp(0., end) - OVERSCAN,
            bottom: view.scrolled.max(0.) + view.height + OVERSCAN,
            at: 0.,
            skipped: 0.,
            gap: 0.,
            children: Vec::new(),
        }
    }

    /// The list has `gap` between its children, which the rows' heights
    /// leave out.
    pub(crate) fn with_gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    /// Something `height` tall that the caller draws above the next row.
    pub(crate) fn past(&mut self, height: f32) {
        self.at += height;
    }

    /// Whether the next row, `height` tall, is in sight.
    pub(crate) fn sees(&self, height: f32) -> bool {
        self.at + height > self.top && self.at < self.bottom
    }

    /// The next row, `height` tall; `keep` builds it out of sight too.
    pub(crate) fn row(&mut self, height: f32, keep: bool, build: impl FnOnce() -> AnyElement) {
        self.try_row(height, keep, || Some(build()));
    }

    /// `row`, for one that may turn out to have nothing to draw.
    pub(crate) fn try_row(
        &mut self,
        height: f32,
        keep: bool,
        build: impl FnOnce() -> Option<AnyElement>,
    ) {
        let height = height + self.gap;
        let seen = self.sees(height);
        self.at += height;
        if !keep && !seen {
            self.skipped += height;
            return;
        }
        #[cfg(test)]
        BUILT.with(|built| built.set(built.get() + 1));
        self.space();
        self.children.extend(build());
    }

    fn space(&mut self) {
        // The empty box has the list's gap after it too.
        let skipped = std::mem::take(&mut self.skipped) - self.gap;
        if skipped > 0. {
            let space = div().flex_none().w_full().h(px(skipped));
            self.children.push(space.into_any_element());
        }
    }

    pub(crate) fn finish(mut self) -> Vec<AnyElement> {
        self.space();
        self.children
    }
}

#[cfg(test)]
#[path = "list_window_tests.rs"]
mod tests;
