// Modified from shin1ohno/herdr-gpui crates/sheprd-gpui/src/terminal_painter/tests.rs at 398c132a06723a0cc1494842a34666d173ec0200
use super::*;
use core::prelude::v1::test;

mod backdrop;
#[path = "../../terminal_view/painter_tests/cell_sprites.rs"]
mod cell_sprites;
mod cells;
mod composition;
#[path = "../../terminal_view/painter_tests/contrast.rs"]
mod contrast;
mod diagnostics;
#[path = "../../terminal_view/painter_tests/fitting.rs"]
mod fitting;
mod font_weight;
mod glyph_cache;
#[path = "../../terminal_view_tests/glyph_columns.rs"]
mod glyph_columns;
mod grid_edges;
// yebisu's own file, so not under `upstream`.
#[path = "../../terminal_painter_tests/image_frames.rs"]
mod image_frames;
#[path = "../../terminal_painter_tests/image_replaced.rs"]
mod image_replaced;
pub(crate) use image_replaced::{picture, placed};
#[path = "../../terminal_view/selection_ink_tests.rs"]
mod ink;
#[path = "../../terminal_view_tests/long_run.rs"]
mod long_run;
// Paint counts are recorded only with the integration-test feature.
mod link_underline;
#[path = "../../terminal_view/painter_tests/look.rs"]
mod look;
#[path = "../../terminal_view_tests/painted.rs"]
pub(super) mod painted;
pub(crate) use painted::count as glyphs_painted;
mod placed_images;
mod prompt_geometry;
#[path = "../../theme_picker/selection_color_tests.rs"]
mod selection_color;
#[path = "../../theme_picker/selection_paint_tests.rs"]
mod selection_ink;
#[path = "../../terminal_view/painter_tests/stub_text.rs"]
mod stub_text;

/// One thing the painter drew, in the order it drew it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Step {
    Background(u32),
    Image(i32),
    /// The glyph of the cell at this index.
    Text(usize),
}

fn cell(symbol: &str) -> CellData {
    CellData {
        symbol: symbol.into(),
        fg: 0,
        bg: 0,
        modifier: 0,
        skip: false,
        hyperlink: None,
    }
}
