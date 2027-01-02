//! A resized frame keeps its cursor on the screen, as Herdr's does. The
//! fixture's cursor is on row 15 (`mock_peer::surface`); a frame that leaves
//! it below the last row makes the client drop the link ("cursor outside
//! frame"), which ended every Simulator check that shrinks the terminal under
//! 15 rows: an iPad mini in landscape with a docked keyboard (#265, #276).

use sheprd_client::protocol::{CellData, FrameData};

/// Moves `frame`'s cursor onto its last column and row when it lies beyond
/// them.
pub(super) fn keep_cursor(frame: &mut FrameData) {
    let (cols, rows) = (frame.width, frame.height);
    if let Some(cursor) = frame.cursor.as_mut() {
        cursor.x = cursor.x.min(cols.saturating_sub(1));
        cursor.y = cursor.y.min(rows.saturating_sub(1));
    }
}

/// The frame at `cols` x `rows`, its cells kept where they fit, its cursor on it.
pub(super) fn resize_frame(frame: &mut FrameData, cols: u16, rows: u16) {
    let old = frame.clone();
    frame.width = cols;
    frame.height = rows;
    let blank = CellData {
        symbol: " ".into(),
        fg: 0,
        bg: 0,
        modifier: 0,
        skip: false,
        hyperlink: None,
    };
    frame.cells = vec![blank; usize::from(cols) * usize::from(rows)];
    for y in 0..old.height.min(rows) {
        for x in 0..old.width.min(cols) {
            frame.cells[usize::from(y) * usize::from(cols) + usize::from(x)] =
                old.cells[usize::from(y) * usize::from(old.width) + usize::from(x)].clone();
        }
    }
    keep_cursor(frame);
}

#[cfg(test)]
mod tests {
    use super::keep_cursor;

    #[test]
    fn a_smaller_frame_keeps_the_cursor_on_its_last_row() {
        let mut frame = crate::mock_peer::surface(1).frame;
        let cursor = |frame: &sheprd_client::protocol::FrameData| {
            frame.cursor.as_ref().map(|cursor| (cursor.x, cursor.y))
        };
        assert_eq!(cursor(&frame), Some((2, 14)), "fixture");
        // A frame that still holds the cursor leaves it.
        super::super::resize_frame(&mut frame, 80, 20);
        assert_eq!(cursor(&frame), Some((2, 14)));
        // 13 rows, an iPad mini in landscape: the last row.
        super::super::resize_frame(&mut frame, 54, 13);
        assert_eq!(cursor(&frame), Some((2, 12)));
        super::super::resize_frame(&mut frame, 1, 1);
        assert_eq!(cursor(&frame), Some((0, 0)));
        // An empty frame cannot hold it either; the cursor stays at 0.
        let mut empty = frame.clone();
        empty.width = 0;
        empty.height = 0;
        keep_cursor(&mut empty);
        assert_eq!(cursor(&empty), Some((0, 0)));
    }
}
