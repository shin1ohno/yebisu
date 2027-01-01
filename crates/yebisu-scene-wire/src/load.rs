//! What one picture makes the painter do. Every operation can be harmless by
//! itself and all of them together too much, so their sums have bounds as well.
//! The host leaves out what goes above them and the client refuses it; both
//! count here, so they never disagree.

use std::collections::HashSet;

use crate::{
    Area, Error, Op, Result, Rgba,
    limits::{MAX_PAINTED_SEGMENTS, MAX_PAINTED_WINDOWS, MAX_SHADOW_WINDOWS, MAX_TINTED_MASKS},
    op::{Paint, Resources},
};

/// Sums over the operations of one picture.
pub(crate) struct Load {
    window: u64,
    shadows: u64,
    painted: u64,
    segments: u64,
    tinted: HashSet<(u32, Rgba)>,
}

impl Load {
    pub fn new(window: Area) -> Self {
        Self {
            window: window.pixels(),
            shadows: 0,
            painted: 0,
            segments: 0,
            tinted: HashSet::new(),
        }
    }

    /// Counts one more operation, or nothing of it if that would be too much.
    pub fn add(&mut self, op: &Op, resources: &impl Resources) -> Result<()> {
        let within = |what, value: u64, max: u64| {
            if value > max {
                return Err(Error::Limit { what, value, max });
            }
            Ok(value)
        };
        let shadows = within(
            "shadow pixels",
            self.shadows + op.shadow_pixels(),
            MAX_SHADOW_WINDOWS * self.window,
        )?;
        let painted = within(
            "painted pixels",
            self.painted + op.painted_pixels(resources),
            MAX_PAINTED_WINDOWS * self.window,
        )?;
        let segments = within(
            "painted path segments",
            self.segments + op.painted_segments(resources),
            MAX_PAINTED_SEGMENTS,
        )?;
        if let Paint::Mask { tile, color, .. } = op.paint
            && !self.tinted.contains(&(tile, color))
        {
            let count = self.tinted.len() as u64 + 1;
            within("tinted masks", count, MAX_TINTED_MASKS)?;
            self.tinted.insert((tile, color));
        }
        (self.shadows, self.painted, self.segments) = (shadows, painted, segments);
        Ok(())
    }
}
