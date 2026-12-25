//! The short way for long output: a build log or a file runs through the
//! screen so fast that only its last lines are ever drawn over. Lines that do
//! nothing but follow each other are judged as the text they are, and the
//! emulator, which costs ten times more, sees only the last screenful.

use super::Masker;
use alacritty_terminal::{
    grid::Dimensions,
    index::{Column, Line, Point},
    term::TermMode,
};
use std::ops::Range;

/// Bytes that have to be saved for the way to be worth it.
const MIN_SKIP: usize = 8 << 10;
/// Bytes that are looked at in one go.
const WINDOW: usize = 256 << 10;
/// Rows and bytes of one page, as for rows that scroll away.
const PAGE_ROWS: usize = 256;
const PAGE_BYTES: usize = 32 << 10;

/// Length of the colour sequence at the start of `bytes`.
pub(super) fn colour(bytes: &[u8]) -> Option<usize> {
    let rest = bytes.strip_prefix(b"\x1b[")?;
    let end = rest
        .iter()
        .position(|byte| !(byte.is_ascii_digit() || matches!(byte, b';' | b':')))?;
    (rest[end] == b'm').then_some(end + 3)
}

/// The bytes from the first to the last line end of `bytes` between which there
/// are only whole lines: text, tabs and colours, each ended by `\r\n`; and
/// where each line begins.
fn lines(bytes: &[u8]) -> Option<(Range<usize>, Vec<usize>)> {
    let mut starts = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            0x20..=0x7e | 0x80.. | b'\t' => at += 1,
            b'\r' if bytes.get(at + 1) == Some(&b'\n') => {
                at += 2;
                starts.push(at);
            }
            0x1b => match colour(&bytes[at..]) {
                Some(length) => at += length,
                None => break,
            },
            // Anything else moves the cursor, or may.
            _ => break,
        }
    }
    let whole = *starts.first()?..*starts.last()?;
    let valid = std::str::from_utf8(&bytes[whole.clone()]).is_ok();
    valid.then_some((whole, starts))
}

impl Masker {
    /// Takes whole lines from the start of what is left of the last event, and
    /// returns how many bytes they were. `start` is the offset of the event,
    /// `at` where the rest begins in it.
    pub(super) fn read_lines(&mut self, start: u64, at: usize) -> usize {
        if !self.short_way || !self.is_plain_screen() {
            return 0;
        }
        let rows = self.tap.rows();
        let Some(rest) = self.held.output_at(start).and_then(|bytes| bytes.get(at..)) else {
            return 0;
        };
        if rest.len() < MIN_SKIP {
            return 0;
        }
        let rest = &rest[..rest.len().min(WINDOW)];
        let Some((whole, starts)) = lines(rest) else {
            return 0;
        };
        // The line that is on the screen already is finished by the emulator,
        // and it draws the last screenful, so that the screen is right again.
        let Some(last) = starts.len().checked_sub(rows + 2) else {
            return 0;
        };
        let skipped = whole.start..starts[last];
        if skipped.len() < MIN_SKIP {
            return 0;
        }
        let head = rest[..skipped.start].to_vec();
        let text = String::from_utf8_lossy(&rest[skipped.clone()]).into_owned();
        self.feed(&head, start + at as u64);
        self.look_at_screen();
        let mut page = self.see(|watch, screen| watch.last_rows(screen));
        let mut judged = page.rows.len();
        let mut offset = start + (at + skipped.start) as u64;
        // The scanner knows the colours of a QR code, and has to go on.
        self.scan(text.as_bytes(), offset);
        let blanks = self.tap.observer().blanks;
        for line in text.split_inclusive('\n') {
            page.push_line(line.trim_end_matches(['\r', '\n']), offset, blanks);
            offset += line.len() as u64;
            if page.rows.len() - judged >= PAGE_ROWS || page.text.len() >= PAGE_BYTES {
                let tail = page.tail();
                judged = tail.rows.len();
                page.goes_on = true;
                self.judge(std::mem::replace(&mut page, tail), false);
            }
        }
        let tail = page.tail();
        if page.rows.len() > judged {
            page.goes_on = true;
            self.judge(page, false);
        }
        // Everything on the screen was judged and is gone; what is drawn next
        // stands below the last line.
        self.tap.restart();
        self.judge_ready();
        let base = offset - self.tap.position();
        self.tap.observer_mut().restart(base);
        self.tap.observer_mut().go_on_from(tail);
        skipped.end
    }

    /// Whether printed lines would do nothing but scroll, and nothing would
    /// notice that the emulator began anew: no region, no saved cursor, no
    /// mode that moves text, and no character cut in half.
    fn is_plain_screen(&self) -> bool {
        let term = self.tap.term();
        let grid = term.grid();
        let odd = TermMode::INSERT | TermMode::ORIGIN | TermMode::LINE_FEED_NEW_LINE;
        !self.tap.alternate()
            && self.tap.region() == (0..grid.screen_lines() as i32)
            && term.mode().contains(TermMode::LINE_WRAP)
            && !term.mode().intersects(odd)
            && grid.saved_cursor.point == Point::new(Line(0), Column(0))
            && self.scanner.is_ground()
            && self.ends_whole
    }
}

#[cfg(test)]
#[path = "plain_tests.rs"]
mod tests;
