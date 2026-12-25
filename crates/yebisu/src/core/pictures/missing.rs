//! Whether a terminal attached again lacks pictures it showed before: the
//! host paints its text again, never the pictures. What is remembered is the
//! text beside them, so nothing is said when that is gone as well.
use sheprd_backend::FrameData;
use std::sync::{Mutex, PoisonError};

/// Terminals remembered over all connections.
const MOST: usize = 64;
/// Shorter lines, such as a bare prompt, say nothing.
const LEAST: usize = 4;

struct Left {
    /// The core's id and the terminal's address.
    terminal: (String, String),
    lines: Vec<String>,
}

static LEFT: Mutex<Vec<Left>> = Mutex::new(Vec::new());

fn lines(frame: &FrameData) -> Vec<String> {
    frame
        .cells
        .chunks(usize::from(frame.width.max(1)))
        .map(|row| {
            let mut row = row.to_vec();
            super::marks::take(&mut row);
            let text: String = row.iter().map(|cell| cell.symbol.as_str()).collect();
            text.trim().to_owned()
        })
        .collect()
}

/// Remembers that `terminal` showed pictures on `frame` when it was left:
/// the line of text above each, or below one that has none above.
pub(super) fn leave(terminal: (String, String), frame: &FrameData, pictures: &[super::Item]) {
    let text = lines(frame);
    let speaks = |line: &&String| line.chars().count() >= LEAST;
    let mut beside = Vec::new();
    for item in pictures {
        let top = (item.top.max(0.) as usize).min(text.len());
        let bottom = ((item.top + item.height).max(0.).ceil() as usize).min(text.len());
        let line = text[..top].iter().rev().find(speaks);
        beside.extend(line.or_else(|| text[bottom..].iter().find(speaks)).cloned());
    }
    let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
    left.retain(|old| old.terminal != terminal);
    if beside.is_empty() {
        return;
    }
    if left.len() == MOST {
        left.remove(0);
    }
    left.push(Left {
        terminal,
        lines: beside,
    });
}

/// Whether `terminal`, attached again and painted as `frame`, still shows the
/// text a picture stood beside. Asked once per attach.
pub(super) fn missing(terminal: &(String, String), frame: &FrameData) -> bool {
    let left = {
        let mut left = LEFT.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(at) = left.iter().position(|old| old.terminal == *terminal) else {
            return false;
        };
        left.remove(at)
    };
    let text = lines(frame);
    left.lines.iter().any(|line| text.contains(line))
}
