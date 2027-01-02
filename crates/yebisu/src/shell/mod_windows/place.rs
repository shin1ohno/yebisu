//! Where a mod's window is: the person's own place and size for it, always
//! drawn inside the app's safe area.
use crate::{layout::Rect, mod_view::ModWindow, shell::style::metric};
use gpui::{Pixels, Point};

/// The smallest a person can make a window: its title bar and a few lines.
const LEAST: (f32, f32) = (200., 120.);

/// What the person moved or resized a window to, before it is held inside.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) struct Place {
    at: Option<(f32, f32)>,
    size: Option<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Grip {
    Title,
    Corner,
}

/// One press on a grip, from where the window was drawn.
#[derive(Clone, Copy, Debug)]
pub(super) struct Drag {
    pub(super) grip: Grip,
    pub(super) from: Point<Pixels>,
    pub(super) start: Rect,
}

impl Place {
    /// Follows `drag` to `to`.
    pub(super) fn drag(&mut self, drag: Drag, to: Point<Pixels>) {
        let by = to - drag.from;
        let (dx, dy) = (f32::from(by.x), f32::from(by.y));
        // The corner that is not dragged stays where it was drawn.
        let Rect { x, y, .. } = drag.start;
        match drag.grip {
            Grip::Title => self.at = Some((x + dx, y + dy)),
            Grip::Corner => {
                self.at = Some((x, y));
                self.size = Some((
                    (drag.start.width + dx).max(LEAST.0),
                    (drag.start.height + dy).max(LEAST.1),
                ));
            }
        }
    }

    /// The rectangle `window` is drawn at. Both the size and the place are
    /// held inside `safe`, so its title bar and corner stay in reach.
    pub(super) fn drawn(&self, window: &ModWindow, safe: Rect) -> Rect {
        let own = self.size.filter(|_| window.resizable);
        let (width, height) = own.unwrap_or(window.size);
        let width = width.max(metric::TOUCH * 2.).min(safe.width);
        let height = height.max(metric::TOUCH * 2.).min(safe.height);
        let middle = (
            safe.x + (safe.width - width) / 2.,
            safe.y + (safe.height - height) / 2.,
        );
        let (x, y) = self.at.or(window.place).unwrap_or(middle);
        Rect::new(
            x.min(safe.right() - width).max(safe.x),
            y.min(safe.bottom() - height).max(safe.y),
            width,
            height,
        )
    }
}
