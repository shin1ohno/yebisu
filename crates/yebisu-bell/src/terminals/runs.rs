//! A parsed screen in the shape devices draw, kept below the size of an answer.

use super::ansi::{self, Color, Style};
use crate::origin::{Run, Screen};
use yebisu_bell_core::framed;

/// Rows sent at most, from the bottom.
const MAX_ROWS: usize = 500;
/// Bytes of the rows as JSON, well below the 1.2 MiB that a reply may have. Text
/// goes before styles, and the bottom before the top.
const MAX_BYTES: usize = 500 * 1024;

/// The 16 palette colors by name, normal then bright.
const COLOR_NAMES: [&str; 8] = [
    "black", "red", "green", "yellow", "blue", "magenta", "cyan", "white",
];

fn color(color: Color) -> Option<String> {
    match color {
        Color::Default => None,
        Color::Named(index) => {
            let name = COLOR_NAMES[usize::from(index % 8)];
            Some(if index >= 8 {
                format!("bright_{name}")
            } else {
                name.to_owned()
            })
        }
        Color::Rgb(r, g, b) => Some(format!("#{r:02x}{g:02x}{b:02x}")),
    }
}

fn run((style, text): (Style, String)) -> Run {
    Run {
        text,
        fg: color(style.fg),
        bg: color(style.bg),
        bold: style.bold,
        dim: style.dim,
        italic: style.italic,
        underline: style.underline,
        strike: style.strike,
        inverse: style.reverse,
        hidden: style.hidden,
    }
}

/// The screen that `text` describes. Its revision is a hash of what is shown.
pub(super) fn screen(text: &str) -> Screen {
    let ansi::Screen {
        lines,
        columns,
        cut,
    } = ansi::parse(text);
    let all = lines.len();
    // From the bottom, which is what a person opens a terminal for.
    let mut room = MAX_BYTES;
    let plain: Vec<(Vec<Run>, usize)> = lines
        .iter()
        .rev()
        .take(MAX_ROWS)
        .map_while(|line| {
            let text = line.iter().map(|(_, text)| text.as_str()).collect();
            let row = match line.len() {
                0 => Vec::new(),
                _ => vec![run((Style::default(), text))],
            };
            let size = size(&row);
            room = room.checked_sub(size)?;
            Some((row, size))
        })
        .collect();
    let mut rows: Vec<Vec<Run>> = Vec::with_capacity(plain.len());
    for (line, (plain, size_of_plain)) in lines.into_iter().rev().zip(plain) {
        // `{"text":""},` for each: a hopeless row is not even built.
        if line.len() * 12 > room + size_of_plain {
            rows.push(plain);
            continue;
        }
        let styled: Vec<Run> = line.into_iter().map(run).collect();
        match (room + size_of_plain).checked_sub(size(&styled)) {
            Some(left) => {
                room = left;
                rows.push(styled);
            }
            None => rows.push(plain),
        }
    }
    rows.reverse();
    let columns = u16::try_from(columns).unwrap_or(u16::MAX);
    let cut = cut || rows.len() < all;
    Screen {
        rev: revision(columns, &rows, cut),
        columns,
        rows,
        cut,
    }
}

/// Bytes of a row inside the JSON of a screen.
fn size(row: &[Run]) -> usize {
    serde_json::to_vec(row).map_or(usize::MAX, |bytes| bytes.len() + 1)
}

/// Equal screens have equal revisions, also after a restart. It stays below
/// 2^53, which every JSON reader keeps exactly.
fn revision(columns: u16, rows: &[Vec<Run>], cut: bool) -> u64 {
    // Runs hold text and flags only, which always serialise.
    let shown = serde_json::to_vec(&(columns, rows, cut)).unwrap_or_default();
    let [a, b, c, d, e, f, g, ..] = framed::sha256(&shown);
    u64::from_be_bytes([0, a >> 3, b, c, d, e, f, g])
}
