//! How much of a card the person has had on the screen. The answer is for all of
//! it, and its author chooses what stands first: so a card that is longer than its
//! place says so, and the yes works once its end was seen.
use crate::shell::scroll_indicator::ScrollIndicator;
use gpui::{IntoElement, ScrollHandle, point, px};

/// What stays on the screen when the person goes on by a page.
const KEPT: f32 = 40.0;

#[derive(Debug, Default)]
pub(super) struct Fold {
    scroll: ScrollIndicator,
    is_long: bool,
    is_read: bool,
}

impl Fold {
    /// What the body of the card follows.
    pub(super) fn handle(&self) -> &ScrollHandle {
        self.scroll.handle()
    }

    /// The thumb of a long card stays, so that nobody has to scroll to learn that
    /// there is more.
    pub(super) fn thumb(&self) -> impl IntoElement + use<> {
        self.scroll.thumb_kept(self.is_long)
    }

    pub(super) const fn is_long(&self) -> bool {
        self.is_long
    }

    /// Its end was on the screen.
    pub(super) const fn is_read(&self) -> bool {
        self.is_read
    }

    /// The card is laid out. True when that told something new.
    pub(super) fn look(&mut self) -> bool {
        let handle = self.scroll.handle();
        if handle.bounds().size.height <= px(0.0) {
            return false;
        }
        let is_end = handle.max_offset().y + handle.offset().y <= px(1.0);
        let before = (self.is_long, self.is_read);
        self.is_long |= !is_end;
        self.is_read |= is_end;
        before != (self.is_long, self.is_read)
    }

    #[cfg(test)]
    pub(super) fn painted(&self) -> Option<gpui::Bounds<gpui::Pixels>> {
        self.scroll.painted()
    }

    /// Goes on by what fits.
    pub(super) fn go_on(&self) {
        let handle = self.scroll.handle();
        let offset = handle.offset();
        let page = (handle.bounds().size.height - px(KEPT)).max(px(KEPT));
        let end = -handle.max_offset().y;
        handle.set_offset(point(offset.x, (offset.y - page).max(end)));
    }
}
