//! `full`: draws the whole screen again and again. Every row has the number of
//! the drawing, and the outermost cells are a closed frame with wide characters
//! next to it, so a row of an older drawing or a cut edge shows. A while after
//! the last change of size it holds still, for the eye.
use std::time::{Duration, Instant};
use unicode_width::UnicodeWidthStr;

/// "Without a gap" for the eye, and no more than the app draws.
const EVERY: Duration = Duration::from_millis(50);

pub(super) struct Full {
    number: u64,
    /// The next drawing, unless it holds still.
    pub(super) next: Option<Instant>,
    /// How long it goes on after a change of size, and until when. A time that
    /// no clock reaches is none.
    after: Duration,
    until: Option<Instant>,
}

impl Full {
    pub(super) fn new(after: Duration) -> Self {
        Self {
            number: 0,
            next: Some(Instant::now()),
            after,
            until: None,
        }
    }

    pub(super) fn resized(&mut self, now: Instant) {
        self.until = now.checked_add(self.after);
        self.next = Some(now);
    }

    pub(super) fn step(&mut self, now: Instant, cols: u16, rows: u16, out: &mut String) {
        self.number += 1;
        self.draw(cols, rows, out);
        let over = self.until.is_some_and(|until| now >= until);
        self.next = (!over).then(|| now + EVERY);
    }

    fn draw(&self, cols: u16, rows: u16, out: &mut String) {
        let (cols, rows) = (usize::from(cols).max(20), usize::from(rows).max(3));
        let number = format!(" {:06} ", self.number);
        out.push_str("\x1b[H");
        for row in 0..rows {
            let (left, fill, right) = match row {
                0 => ("┌─", "─", "─┐"),
                row if row == rows - 1 => ("└─", "─", "─┘"),
                _ => ("│漢", " ", "字│"),
            };
            let used = left.width() + number.width() + right.width();
            // The last cell of the screen must not scroll it.
            out.push_str(&format!("\x1b[{};1H", row + 1));
            out.push_str(left);
            out.push_str(&number);
            out.push_str(&fill.repeat(cols - used));
            out.push_str(right);
        }
    }
}
