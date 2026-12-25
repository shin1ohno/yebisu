//! How wide tabs draw: whole names while the row has room, else a cut.
use super::{CLOSE_WIDTH, MAX_TAB_WIDTH, MIN_TAB_WIDTH, TAB_PADDING, metric, weight};
use crate::shell::text_size::text_width;
use gpui::Window;
use yebisu_parity::map::MapSpec;

/// The width no tab of a strip `available` wide may pass: enough for every
/// name while all tabs fit, else an equal share of what the shorter tabs
/// leave, but no less than `MAX_TAB_WIDTH`; the strip then scrolls.
pub(super) fn tab_cap(natural: &[f32], available: f32) -> f32 {
    let mut widths = natural.to_vec();
    widths.sort_by(f32::total_cmp);
    let mut room = available;
    for (index, width) in widths.iter().enumerate() {
        let share = room / (widths.len() - index) as f32;
        if *width > share {
            return share.floor().max(MAX_TAB_WIDTH);
        }
        room -= width;
    }
    available.max(MAX_TAB_WIDTH)
}

/// The width of a tab that shows all of `label`, as `tab_element` lays it
/// out: the name takes its semibold room, and the dot its own, whether the tab
/// is selected or not. `map` is for a tab with its panes drawn before the name.
pub(super) fn tab_natural_width(label: &str, dot: bool, map: bool, window: &Window) -> f32 {
    let name = text_width(label, weight::SEMIBOLD, window);
    let before = |shown: bool, width: f32| {
        if shown {
            width + metric::INLINE_GAP
        } else {
            0.
        }
    };
    let width = TAB_PADDING
        + before(map, MapSpec::MINI.width)
        + before(dot, metric::SMALL_DOT)
        + name
        + CLOSE_WIDTH
        + metric::LINE;
    width.max(MIN_TAB_WIDTH)
}

#[cfg(test)]
#[path = "widths_tests.rs"]
mod tests;
