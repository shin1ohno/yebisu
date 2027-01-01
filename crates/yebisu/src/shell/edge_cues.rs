//! A fade at the edge of a sideways row that has more past it, from the first
//! frame on (herdr-app #1048): a name cut at the row's end otherwise looks
//! like all there is until somebody happens to scroll. It takes no touches and
//! is no accessibility element, as every item of the row is one already.
use crate::shell::style::metric;
use gpui::{
    Background, Bounds, Corners, Div, Pixels, ScrollHandle, Stateful, canvas, fill,
    linear_color_stop, linear_gradient, prelude::*, px, rgb, rgba, size,
};
use std::{cell::Cell, rc::Rc};

/// Where a row's fades are, left and right.
pub(crate) type Edges = [Option<Bounds<Pixels>>; 2];

/// One sideways row: the handle it is tracked with and its fades.
#[derive(Clone, Debug, Default)]
pub(crate) struct EdgeCue {
    handle: ScrollHandle,
    painted: Rc<Cell<Edges>>,
}

/// One cue per row that scrolls sideways.
#[derive(Clone, Debug, Default)]
pub(crate) struct EdgeCues {
    pub(crate) edit_bar: EdgeCue,
    pub(crate) keys: EdgeCue,
    pub(crate) tabs: EdgeCue,
}

/// The fades of a row at `bounds`, scrolled `scrolled` of `max` to its end.
/// Half a point is rounding, not content.
fn edges(bounds: Bounds<Pixels>, max: Pixels, scrolled: Pixels) -> Edges {
    let width = px(metric::EDGE_FADE).min(bounds.size.width / 2.);
    let fade = size(width, bounds.size.height);
    let mut right = Bounds::new(bounds.origin, fade);
    right.origin.x = bounds.right() - width;
    [
        (scrolled > px(0.5)).then_some(Bounds::new(bounds.origin, fade)),
        (max - scrolled > px(0.5)).then_some(right),
    ]
}

/// From nothing to `ground`, the row's own background, at `angle`.
fn shade(ground: u32, angle: f32) -> Background {
    linear_gradient(
        angle,
        linear_color_stop(rgba(ground << 8), 0.),
        linear_color_stop(rgb(ground), 1.),
    )
}

impl EdgeCue {
    /// `row`, complete with its items, with a fade in `ground` over each edge
    /// that has more past it. `radius` is the row's own corners'.
    pub(crate) fn on(&self, row: Stateful<Div>, ground: u32, radius: f32) -> Stateful<Div> {
        self.over(&self.handle, row, ground, radius)
    }

    /// `on`, for a row that is scrolled through a `handle` of its own.
    pub(crate) fn over(
        &self,
        handle: &ScrollHandle,
        row: Stateful<Div>,
        ground: u32,
        radius: f32,
    ) -> Stateful<Div> {
        let (handle, shown) = (handle.clone(), self.painted.clone());
        row.track_scroll(&handle.clone()).child(
            canvas(
                |_, _, _| (),
                move |_, _, window, _| {
                    let painted = edges(handle.bounds(), handle.max_offset().x, -handle.offset().x);
                    let radius = px(radius);
                    let left = Corners {
                        top_left: radius,
                        bottom_left: radius,
                        ..Corners::default()
                    };
                    let right = Corners {
                        top_right: radius,
                        bottom_right: radius,
                        ..Corners::default()
                    };
                    for (edge, (angle, corners)) in
                        painted.into_iter().zip([(270., left), (90., right)])
                    {
                        if let Some(bounds) = edge {
                            let shade = shade(ground, angle);
                            window.paint_quad(fill(bounds, shade).corner_radii(corners));
                        }
                    }
                    shown.set(painted);
                },
            )
            .absolute()
            .top_0()
            .left_0()
            .size_0(),
        )
    }

    /// The fades painted last.
    #[cfg(test)]
    pub(crate) fn painted(&self) -> Edges {
        self.painted.get()
    }
}

#[cfg(test)]
#[path = "edge_cues_tests.rs"]
mod tests;
