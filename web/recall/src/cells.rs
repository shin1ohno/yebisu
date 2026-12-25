//! A screen as numbers for the page: columns, rows, cursor column, cursor row,
//! cursor shown; then four per cell: character (or the index of a longer text),
//! ink, ground, flags.

use yebisu_recall::screen::{CellView, Color, Frame, Style};

const DEFAULT: u32 = 0x100_0000;
const INDEXED: u32 = 0x200_0000;
/// The first one is `Style`'s bits; these come above them.
const WIDE: u32 = 1 << 16;
const COVERED: u32 = 1 << 17;
const TEXT: u32 = 1 << 18;

fn color(color: Color) -> u32 {
    match color {
        Color::Default => DEFAULT,
        Color::Indexed(at) => INDEXED | u32::from(at),
        Color::Rgb([r, g, b]) => u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
    }
}

/// Fills `out`, and `texts` with the characters that have combining marks.
pub fn write(frame: &Frame, out: &mut Vec<u32>, texts: &mut Vec<String>) {
    out.clear();
    texts.clear();
    let cursor = &frame.cursor;
    out.extend([
        u32::from(frame.cols),
        u32::from(frame.rows),
        u32::from(cursor.col),
        u32::from(cursor.row),
        u32::from(cursor.visible),
    ]);
    for CellView { text, fg, bg, flags, width } in &frame.cells {
        let mut bits = u32::from(flags.bits() & !Style::WRAPS.bits());
        bits |= match width {
            0 => COVERED,
            2 => WIDE,
            _ => 0,
        };
        let shown = if text.marks().is_empty() {
            text.first() as u32
        } else {
            bits |= TEXT;
            texts.push(text.to_string());
            (texts.len() - 1) as u32
        };
        out.extend([shown, color(*fg), color(*bg), bits]);
    }
}
