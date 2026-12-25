use super::*;
use crate::herdr1::row::{Span, fold, parse};
use alacritty_terminal::{
    Term,
    event::VoidListener,
    grid::Dimensions,
    index::{Column, Line},
    term::{Config, cell::Flags},
    vte::ansi::Processor,
};

struct Size(usize, usize);
impl Dimensions for Size {
    fn total_lines(&self) -> usize {
        self.1
    }
    fn screen_lines(&self) -> usize {
        self.1
    }
    fn columns(&self) -> usize {
        self.0
    }
}

/// The emulator that replays recordings.
struct Player {
    term: Term<VoidListener>,
    parser: Processor,
    cols: usize,
    rows: usize,
}

impl Player {
    fn new(cols: usize, rows: usize) -> Self {
        Self {
            term: Term::new(Config::default(), &Size(cols, rows), VoidListener),
            parser: Processor::new(),
            cols,
            rows,
        }
    }

    fn feed(&mut self, drawing: &Drawing) {
        if drawing.fresh {
            *self = Self::new(self.cols, self.rows);
        }
        for piece in &drawing.pieces {
            self.parser.advance(&mut self.term, piece);
        }
    }

    /// Cells of all rows from the oldest on, and whether each row wraps.
    fn rows(&self, from: i32) -> Vec<(String, bool)> {
        let grid = self.term.grid();
        (from..self.rows as i32)
            .map(|line| {
                let row = &grid[Line(line)];
                let mut text = String::new();
                for column in 0..self.cols {
                    let cell = &row[Column(column)];
                    if !cell
                        .flags
                        .intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER)
                    {
                        text.push(cell.c);
                        text.extend(cell.zerowidth().into_iter().flatten());
                    }
                }
                let wraps = row[Column(self.cols - 1)].flags.contains(Flags::WRAPLINE);
                (text.trim_end().to_owned(), wraps)
            })
            .collect()
    }

    fn history(&self) -> Vec<(String, bool)> {
        let size = i32::try_from(self.term.grid().history_size()).unwrap_or(0);
        let mut rows = self.rows(-size);
        rows.truncate(size as usize);
        rows
    }

    fn assert_shows(&self, target: &[Row], history: usize) {
        let expected: Vec<(String, bool)> = target
            .iter()
            .map(|row| (row.text().trim_end().to_owned(), row.wrapped))
            .collect();
        assert_eq!(self.rows(0), expected[expected.len() - self.rows..]);
        let gone = self.history();
        assert_eq!(gone[gone.len() - history..], expected[..history]);
    }

    fn colour(&self, line: i32, column: usize) -> String {
        format!("{:?}", self.term.grid()[Line(line)][Column(column)].fg)
    }
}

fn plain(lines: &[&str]) -> Vec<Row> {
    lines.iter().map(|line| Row::plain(line, false)).collect()
}

/// A line as the rows it wraps into.
fn wrapped(line: &str, cols: u16) -> Vec<Row> {
    let parts = fold(line, cols);
    let last = parts.len() - 1;
    let rows = parts.iter().enumerate();
    rows.map(|(at, part)| Row::plain(part, at < last)).collect()
}

fn size(drawing: &Drawing) -> usize {
    drawing.pieces.iter().map(Vec::len).sum()
}

#[test]
fn the_same_screen_costs_nothing() {
    let screen = plain(&["one", "two", "", ""]);
    assert_eq!(draw(Some(&screen), &screen, 20, 4), None);
}

#[test]
fn one_changed_row_is_one_row() {
    let was = plain(&["one", "two", "three", "4 working", "", "", "", ""]);
    let mut player = Player::new(20, 8);
    let first = draw(None, &was, 20, 8).unwrap_or_else(|| panic!("a drawing"));
    assert!(first.fresh);
    player.feed(&first);
    player.assert_shows(&was, 0);
    let is = plain(&["one", "two", "three", "5 done", "", "", "", ""]);
    let next = draw(Some(&was), &is, 20, 8).unwrap_or_else(|| panic!("a drawing"));
    assert!(!next.fresh);
    assert!(size(&next) < 20, "{next:?}");
    player.feed(&next);
    player.assert_shows(&is, 0);
}

#[test]
fn a_new_screen_starts_afresh() {
    let was = plain(&["a", "b", "c", "d"]);
    let is = plain(&["w", "x", "y", "d"]);
    let drawing = draw(Some(&was), &is, 20, 4).unwrap_or_else(|| panic!("a drawing"));
    assert!(drawing.fresh);
    let mut player = Player::new(20, 4);
    player.feed(&drawing);
    player.assert_shows(&is, 0);
}

#[test]
fn rows_scroll_out_once_and_keep_their_colours() {
    let was = parse("\x1b[31mred\x1b[0m\r\ntwo\r\nthree\r\n$ ", 4);
    let mut player = Player::new(20, 4);
    player.feed(&draw(None, &was, 20, 4).unwrap_or_else(|| panic!("a drawing")));
    // The history is text without colours; the rest is the new screen.
    let mut target = plain(&["red", "two"]);
    target.extend(plain(&["three", "$ ls", "file", "$ "]));
    let next = draw(Some(&was), &target, 20, 4).unwrap_or_else(|| panic!("a drawing"));
    player.feed(&next);
    player.assert_shows(&target, 2);
    assert!(player.colour(-2, 0).contains("Red") || player.colour(-2, 0).contains("(1)"));
    assert!(size(&next) < 60, "only what is new: {next:?}");
}

#[test]
fn a_flood_goes_through_the_history_in_pieces() {
    let was = plain(&["$ make", "", "", ""]);
    let mut player = Player::new(40, 4);
    player.feed(&draw(None, &was, 40, 4).unwrap_or_else(|| panic!("a drawing")));
    let lines: Vec<String> = (0..5000)
        .map(|n| format!("line {n} of a long build 日本"))
        .collect();
    let target: Vec<Row> = std::iter::once("$ make")
        .chain(lines.iter().map(String::as_str))
        .map(|line| Row::plain(line, false))
        .collect();
    let next = draw(Some(&was), &target, 40, 4).unwrap_or_else(|| panic!("a drawing"));
    assert!(next.pieces.len() > 1);
    assert!(next.pieces.iter().all(|piece| piece.len() < PIECE + 1000));
    player.feed(&next);
    player.assert_shows(&target, 4997);
}

#[test]
fn wrapped_lines_stay_one_line() {
    let long = "The quick brown 狐 jumps over the lazy 犬 and goes on for a while.";
    // On the screen, across the edge of it, and wholly in the history.
    for before in 0..6 {
        let mut was = vec![Row::plain("$ cat", false)];
        was.resize(4, Row::default());
        let mut player = Player::new(11, 4);
        player.feed(&draw(None, &was, 11, 4).unwrap_or_else(|| panic!("a drawing")));
        let mut target = vec![Row::plain("$ cat", false)];
        target.extend(wrapped(long, 11));
        for n in 0..before {
            target.push(Row::plain(&format!("after {n}"), false));
        }
        let scrolled = target.len() - 4;
        let next = draw(Some(&was), &target, 11, 4).unwrap_or_else(|| panic!("a drawing"));
        player.feed(&next);
        player.assert_shows(&target, scrolled);
    }
}

#[test]
fn a_line_that_grows_over_the_bottom_wraps() {
    let was = plain(&["one", "two", "three", "0123456789"]);
    let mut player = Player::new(10, 4);
    player.feed(&draw(None, &was, 10, 4).unwrap_or_else(|| panic!("a drawing")));
    let mut target = plain(&["one", "two", "three"]);
    target.extend(wrapped("0123456789abc", 10));
    player.feed(&draw(Some(&was), &target, 10, 4).unwrap_or_else(|| panic!("a drawing")));
    player.assert_shows(&target, 1);
    // And shrinks again: the mark goes with it.
    let was = target[1..].to_vec();
    let is = plain(&["two", "three", "0123456789", "new"]);
    player.feed(&draw(Some(&was), &is, 10, 4).unwrap_or_else(|| panic!("a drawing")));
    player.assert_shows(&is, 0);
}

#[test]
fn a_row_counted_too_wide_stays_in_its_row() {
    // Herdr draws the family in two cells, the replay in six.
    let row = "a 👨\u{200d}👩\u{200d}👧 bc";
    let is = plain(&["top", row, "below", ""]);
    let mut player = Player::new(8, 4);
    player.feed(&draw(None, &is, 8, 4).unwrap_or_else(|| panic!("a drawing")));
    let rows = player.rows(0);
    assert_eq!((rows[0].0.as_str(), rows[2].0.as_str()), ("top", "below"));
    assert!(!rows[1].1);
}

#[test]
fn any_change_replays_to_the_same_screen() {
    // Random screens with colours, wide letters and wraps, each drawn over the
    // one before it.
    let mut seed = 7_u64;
    let mut random = move |below: usize| {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        (seed % below as u64) as usize
    };
    let words = ["error", "日本語", "e\u{301}", "=>", "✅", "ok", " ", "漢"];
    let (cols, rows) = (17_u16, 6_usize);
    let mut player = Player::new(cols.into(), rows);
    let mut shown: Option<Vec<Row>> = None;
    for _ in 0..1000 {
        let mut target = shown.clone().unwrap_or_default();
        if random(3) == 0 {
            for _ in 0..random(4) {
                let at = random(target.len().max(1)).min(target.len());
                target.insert(at, Row::default());
            }
        }
        for _ in 0..=random(3) {
            let line: String = (0..random(9)).map(|_| words[random(words.len())]).collect();
            let mut new = wrapped(line.trim(), cols);
            if new.len() == 1 && random(2) == 0 {
                for span in &mut new[0].spans {
                    *span = Span {
                        style: format!("\x1b[3{}m", random(8)),
                        text: span.text.clone(),
                    };
                }
            }
            target.extend(new);
        }
        if random(4) == 0 {
            target.truncate(rows.max(target.len() / 2));
        }
        target.resize(target.len().max(rows), Row::default());
        // A wrap needs its next row.
        for at in 0..target.len() {
            let next = target.get(at + 1).and_then(|row| row.chars().next());
            let full = target[at].width() + usize::from(next.is_some_and(|c| cells(c) > 1));
            target[at].wrapped &= next.is_some_and(|c| cells(c) > 0) && full >= usize::from(cols);
        }
        if let Some(drawing) = draw(shown.as_deref(), &target, cols, rows) {
            player.feed(&drawing);
        }
        player.assert_shows(&target, target.len() - rows);
        shown = Some(target[target.len() - rows..].to_vec());
    }
}
