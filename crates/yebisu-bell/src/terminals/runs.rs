//! A parsed screen in the shape devices draw, kept below the size of an answer.

use super::ansi::{self, Color, Style};
use crate::origin::{Run, Screen};
use yebisu_bell_core::framed;

/// Rows sent at most, from the bottom.
const MAX_ROWS: usize = 500;
/// Runs sent at most. A run costs up to about 100 bytes besides its text, and
/// a screen may be at most 512 KiB; rows above the budget lose their styles.
const MAX_RUNS: usize = 3_000;
/// Text sent at most, from the bottom.
const MAX_TEXT: usize = 160 * 1024;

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
    let ansi::Screen { lines, columns } = ansi::parse(text);
    let mut runs = 0;
    let mut bytes = 0;
    let mut rows: Vec<Vec<Run>> = Vec::new();
    // From the bottom, which is what a person opens a terminal for.
    for line in lines.into_iter().rev().take(MAX_ROWS) {
        bytes += line.iter().map(|(_, text)| text.len()).sum::<usize>();
        if bytes > MAX_TEXT {
            break;
        }
        runs += line.len();
        if runs <= MAX_RUNS {
            rows.push(line.into_iter().map(run).collect());
        } else {
            let text: String = line.into_iter().map(|(_, text)| text).collect();
            rows.push(vec![run((Style::default(), text))]);
        }
    }
    rows.reverse();
    let columns = u16::try_from(columns).unwrap_or(u16::MAX);
    Screen {
        rev: revision(columns, &rows),
        columns,
        rows,
    }
}

/// Equal screens have equal revisions, also after a restart. It stays below
/// 2^53, which every JSON reader keeps exactly.
fn revision(columns: u16, rows: &[Vec<Run>]) -> u64 {
    // Runs hold text and flags only, which always serialise.
    let shown = serde_json::to_vec(&(columns, rows)).unwrap_or_default();
    let [a, b, c, d, e, f, g, ..] = framed::sha256(&shown);
    u64::from_be_bytes([0, a >> 3, b, c, d, e, f, g])
}
