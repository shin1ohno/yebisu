//! Words that were on the screen only while one entry of a recording was drawn.
//! A program can print more in one piece than the screen has rows, and the
//! recording has no moment inside of that: the entry is drawn again here, a few
//! lines at a time, up to where the words stand.
use super::{Mark, picture};
use sheprd_client::protocol::FrameData;
use std::sync::Arc;
use yebisu_recall::{model::Event, normal, screen::Screen, segment::Segment};

/// Parts that one entry is drawn in at most.
const PARTS: usize = 512;
/// Bytes of a part without a line break at most: full-screen programs draw
/// several screens in one piece.
const LONG: usize = 4 << 10;

/// The first screen inside of the entry `seq` that has the words, and where.
pub(super) fn find(
    segment: &Segment,
    seq: u64,
    quote: &str,
) -> Option<(Arc<FrameData>, Arc<[Mark]>)> {
    let words = normal::normalize(quote).text;
    if words.is_empty() {
        return None;
    }
    let keys = &segment.head().keys;
    let key = keys.partition_point(|key| key.seq <= seq).checked_sub(1)?;
    let from = keys.get(key)?.seq;
    let (mut size, mut screen) = ((80, 24), None);
    for entry in segment.entries() {
        let entry = entry.ok()?;
        if let Some(Event::Size { cols, rows }) = entry.event {
            size = (cols, rows);
        }
        if entry.seq > seq {
            return None;
        }
        if entry.seq < from {
            continue;
        }
        let screen = screen.get_or_insert_with(|| Screen::new(size.0, size.1));
        match entry.event {
            Some(Event::Output(bytes)) if entry.seq == seq => {
                return draw(screen, &bytes, &words, quote);
            }
            Some(event) => screen.apply(&event),
            None => {}
        }
    }
    None
}

fn draw(
    screen: &mut Screen,
    bytes: &[u8],
    words: &str,
    quote: &str,
) -> Option<(Arc<FrameData>, Arc<[Mark]>)> {
    // No line passes unseen when half of the screen moves at a time.
    let lines = usize::from(screen.rows() / 2).max(1);
    let least = bytes.len() / PARTS;
    let mut rest = bytes;
    while !rest.is_empty() {
        let mut breaks = 0;
        let end = rest.iter().enumerate().position(|(at, byte)| {
            breaks += usize::from(*byte == b'\n');
            at >= least && (breaks >= lines || at >= LONG)
        });
        let (part, later) = rest.split_at(end.map_or(rest.len(), |end| end + 1));
        rest = later;
        screen.apply(&Event::Output(part.to_vec()));
        // Much cheaper than a picture of each part.
        let text = screen.text().join("\n");
        if !normal::normalize(&text).text.contains(words) {
            continue;
        }
        let frame = Arc::new(picture::frame(&screen.frame()));
        let marks = picture::marks(&frame, quote);
        if !marks.is_empty() {
            return Some((frame, marks));
        }
    }
    None
}

#[cfg(test)]
#[path = "within_tests.rs"]
mod tests;
