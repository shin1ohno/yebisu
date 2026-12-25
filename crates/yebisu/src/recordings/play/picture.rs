//! The replayed screen as the terminal painter takes it, and where a quote is
//! on it.
use super::Mark;
use sheprd_client::protocol::{CellData, CursorState, FrameData};
use std::sync::Arc;
use yebisu_recall::{
    normal,
    screen::{Color, CursorShape, Frame, Style},
};

/// The painter's colours: 0 is the theme's own, 1 to 16 its palette.
const INDEXED: u32 = 1 << 24;
const RGB: u32 = 2 << 24;
/// The painter's style bits, as `sheprd-terminal` numbers them.
const STYLES: [(Style, u16); 12] = [
    (Style::BOLD, 1),
    (Style::DIM, 1 << 1),
    (Style::ITALIC, 1 << 2),
    (Style::UNDERLINE, 1 << 3),
    (Style::DOUBLE_UNDERLINE, 1 << 3),
    (Style::CURLY_UNDERLINE, 1 << 3),
    (Style::DOTTED_UNDERLINE, 1 << 3),
    (Style::DASHED_UNDERLINE, 1 << 3),
    (Style::INVERSE, 1 << 6),
    (Style::HIDDEN, 1 << 7),
    (Style::STRIKE, 1 << 8),
    (Style::WRAPS, 1 << 9),
];
/// Places of one quote that are marked.
const MAX_MARKS: usize = 64;

pub(super) fn frame(frame: &Frame) -> FrameData {
    let cells = frame.cells.iter().map(|cell| {
        let covered = cell.width == 0;
        CellData {
            symbol: if covered {
                String::new()
            } else {
                cell.text.to_string()
            },
            fg: color(cell.fg),
            bg: color(cell.bg),
            modifier: STYLES
                .iter()
                .filter(|(style, _)| cell.flags.contains(*style))
                .fold(0, |bits, (_, bit)| bits | bit),
            skip: covered,
            hyperlink: None,
        }
    });
    let cursor = frame.cursor;
    let steady = u8::from(!cursor.blinking);
    FrameData {
        cells: cells.collect(),
        width: frame.cols,
        height: frame.rows,
        cursor: Some(CursorState {
            x: cursor.col,
            y: cursor.row,
            visible: cursor.visible,
            shape: steady
                + match cursor.shape {
                    CursorShape::Block => 1,
                    CursorShape::Underline => 3,
                    CursorShape::Bar => 5,
                },
        }),
        hyperlinks: Vec::new(),
        graphics: Vec::new(),
    }
}

fn color(color: Color) -> u32 {
    match color {
        Color::Default => 0,
        Color::Indexed(index @ 0..16) => u32::from(index) + 1,
        Color::Indexed(index) => INDEXED | u32::from(index),
        Color::Rgb([r, g, b]) => RGB | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
    }
}

/// Where a quote stands on the screen, compared as search compares it: blanks,
/// frames and line breaks do not count.
pub(super) fn marks(frame: &FrameData, quote: &str) -> Arc<[Mark]> {
    let quote = normal::normalize(quote).text;
    let width = usize::from(frame.width);
    if quote.is_empty() || width == 0 {
        return Arc::default();
    }
    let mut text = String::with_capacity(frame.cells.len() + frame.cells.len() / width);
    // Where each cell's text starts.
    let mut starts = Vec::with_capacity(frame.cells.len());
    for row in frame.cells.chunks(width) {
        for cell in row {
            starts.push(text.len());
            text.push_str(&cell.symbol);
        }
        text.push('\n');
    }
    let folded = normal::normalize(&text);
    let mut marks: Vec<Mark> = Vec::new();
    for (found, _) in folded.text.match_indices(&quote) {
        let Some(source) = folded.source(found..found + quote.len()) else {
            continue;
        };
        // The cell that holds the first byte, and the one behind the last.
        let first = starts.partition_point(|start| *start <= source.start);
        let first = first.saturating_sub(1);
        let mut last = starts.partition_point(|start| *start < source.end);
        // A wide character covers the next cell too.
        while frame.cells.get(last).is_some_and(|cell| cell.skip) {
            last += 1;
        }
        for row in first / width..last.div_ceil(width) {
            let from = first.max(row * width) - row * width;
            let to = last.min((row + 1) * width) - row * width;
            // Nothing is marked in the blanks before and behind the words.
            let cells = &frame.cells[row * width..(row + 1) * width];
            let blank = |cell: &CellData| !cell.skip && cell.symbol.trim().is_empty();
            let from = from
                + cells[from..to]
                    .iter()
                    .take_while(|cell| blank(cell))
                    .count();
            let empty = cells[from..to].iter().rev().take_while(|cell| blank(cell));
            let to = to - empty.count();
            if from < to && marks.len() < MAX_MARKS {
                marks.push(Mark {
                    row: side(row),
                    columns: side(from)..side(to),
                });
            }
        }
    }
    marks.into()
}

fn side(cells: usize) -> u16 {
    u16::try_from(cells).unwrap_or(u16::MAX)
}

#[cfg(test)]
#[path = "picture_tests.rs"]
mod tests;
