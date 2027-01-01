//! A text of the host in lines that fit, for a list whose rows have one height.
//! Letters that hide or turn others are shown as a mark, as in names. Few letters
//! have no width, so a line that fits is short for the text system as well.
use crate::remote_scene::letters::marked_line;
use unicode_width::UnicodeWidthChar as _;

/// More are not made; a text of a megabyte can have as many line breaks.
pub(super) const MAX_LINES: usize = 200_000;
const TAB: usize = 4;

/// The lines of `text`, none wider than `columns`. True when some are missing.
pub(super) fn wrapped(text: &str, columns: usize) -> (Vec<String>, bool) {
    let columns = columns.max(8);
    let mut lines = Vec::new();
    for line in text.split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        let (mut row, mut width) = (String::new(), 0);
        for letter in marked_line(line).chars() {
            if lines.len() >= MAX_LINES {
                return (lines, true);
            }
            let (letter, count) = match letter {
                '\t' => (' ', TAB - width % TAB),
                letter => (letter, 1),
            };
            let wide = if count > 1 {
                count
            } else {
                letter.width().unwrap_or(1)
            };
            if width + wide > columns {
                lines.push(std::mem::take(&mut row));
                width = 0;
            }
            row.extend(std::iter::repeat_n(letter, count));
            width += wide;
        }
        if lines.len() >= MAX_LINES {
            return (lines, true);
        }
        lines.push(row);
    }
    // A break at the end begins no line.
    if lines.len() > 1 && lines.last().is_some_and(String::is_empty) {
        lines.pop();
    }
    (lines, false)
}

#[cfg(test)]
#[path = "lines_tests.rs"]
mod tests;
