//! Hand-made frames for the tests: text rows as each server sends them.
use sheprd_client::protocol::{CellData, CursorState, FrameData, PaneSurfaceFrame};
use unicode_width::UnicodeWidthChar;

pub(super) fn cell(symbol: &str) -> CellData {
    CellData {
        symbol: symbol.into(),
        fg: 0,
        bg: 0,
        modifier: 0,
        skip: false,
        hyperlink: None,
    }
}

/// `rows` of text at the left edge of a `cols` x `height` grid, the cursor at
/// `caret`. Wide characters are followed by Herdr 2's `skip` cell.
pub(super) fn page(cols: u16, height: u16, rows: &[&str], caret: (u16, u16)) -> FrameData {
    let mut frame = FrameData {
        width: cols,
        height,
        cells: vec![cell(" "); usize::from(cols) * usize::from(height)],
        cursor: Some(CursorState {
            x: caret.0,
            y: caret.1,
            visible: true,
            shape: 1,
        }),
        hyperlinks: vec![],
        graphics: vec![],
    };
    for (y, row) in (0u16..).zip(rows) {
        write(&mut frame, (0, y), row);
    }
    frame
}

/// `text` from cell `(x, y)` on.
pub(super) fn write(frame: &mut FrameData, (x, y): (u16, u16), text: &str) {
    let mut at = usize::from(y) * usize::from(frame.width) + usize::from(x);
    for c in text.chars() {
        frame.cells[at] = cell(&c.to_string());
        at += 1;
        if c.width() == Some(2) {
            frame.cells[at] = CellData {
                skip: true,
                ..cell("")
            };
            at += 1;
        }
    }
}

/// A whole-frame surface of `boot-v1` at projection 7, as `mock_peer`'s.
pub(super) fn surface(frame: FrameData, revision: u64) -> PaneSurfaceFrame {
    let mut surface = crate::mock_peer::surface(7);
    surface.frame = frame;
    surface.surface_revision = revision;
    surface.panes.clear();
    surface.graphics = Default::default();
    surface
}

/// One row's text without its blank end.
pub(super) fn row(frame: &FrameData, y: u16) -> String {
    let start = usize::from(y) * usize::from(frame.width);
    let cells = &frame.cells[start..start + usize::from(frame.width)];
    let text: String = cells.iter().map(|cell| cell.symbol.as_str()).collect();
    text.trim_end().to_owned()
}
