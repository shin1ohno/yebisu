use super::{noise::Noise, *};
use alacritty_terminal::grid::Grid;
use std::collections::HashSet;

/// `count` seeds from 0, or those of `YEBISU_SEEDS=from+count` for a long run.
fn seeds(count: u64) -> Range<u64> {
    let range = std::env::var("YEBISU_SEEDS").unwrap_or_default();
    match range.split_once('+') {
        Some((from, count)) => {
            let number = |text: &str| text.parse().unwrap_or(0);
            number(from)..number(from) + number(count)
        }
        None => 0..count,
    }
}

fn text(grid: &Grid<Cell>, first: i32) -> Vec<String> {
    (first..grid.screen_lines() as i32)
        .map(|line| {
            let mut text = String::new();
            row_text(&grid[Line(line)][..], &mut text);
            text
        })
        .collect()
}

/// Text of every reported row, and in which order.
#[derive(Default)]
struct Seen {
    ops: Vec<(Op, Range<i32>)>,
    rows: HashSet<String>,
}

impl Observer for Seen {
    const OVERWRITE: bool = true;

    fn before(&mut self, op: Op, rows: Range<i32>, grid: &Grid<Cell>) {
        self.ops.push((op, rows.clone()));
        for line in rows {
            let mut text = String::new();
            row_text(&grid[Line(line)][..], &mut text);
            self.rows.insert(text);
        }
    }
}

fn ops(cols: u16, rows: u16, setup: &str, then: &str) -> Vec<(Op, Range<i32>)> {
    let mut tap = Tap::new(cols, rows, 10, Seen::default());
    tap.feed(setup.as_bytes());
    tap.observer_mut().ops.clear();
    tap.feed(then.as_bytes());
    std::mem::take(&mut tap.observer_mut().ops)
}

#[test]
fn rows_are_reported_before_they_go() {
    let full = "one\r\ntwo\r\nthree";
    assert_eq!(ops(9, 3, full, "\r\n"), [(Op::Scrollback, 0..1)]);
    assert_eq!(
        ops(9, 3, &format!("\x1b[?1049h{full}"), "\n"),
        [(Op::ScrollLost, 0..1)]
    );
    assert_eq!(
        ops(9, 3, &format!("{full}\x1b[2;3r"), "\x1b[2S"),
        [(Op::ScrollLost, 1..3)]
    );
    assert_eq!(ops(9, 3, full, "\x1b[2J"), [(Op::ClearAll, 0..3)]);
    assert_eq!(ops(9, 3, full, "\x1b[2K"), [(Op::ClearLine, 2..3)]);
    assert_eq!(
        ops(9, 3, &format!("{full}\x1b[1;1H"), "\x1b[M"),
        [(Op::DeleteLines, 0..1)]
    );
    assert_eq!(
        ops(9, 3, &format!("{full}\x1b[2;1H"), "\x1b[L"),
        [(Op::InsertLines, 2..3)]
    );
    assert_eq!(ops(9, 3, full, "\x1b[?1049h"), [(Op::AltEnter, 0..3)]);
    assert_eq!(ops(9, 3, full, "\x1bc"), [(Op::Reset, 0..3)]);
}

#[test]
fn a_repainted_row_is_reported_once_and_whole() {
    let changed = ops(9, 3, "hello\r", "world");
    assert_eq!(changed, [(Op::Overwrite, 0..1)]);
    // The same text again destroys nothing.
    assert_eq!(ops(9, 3, "hello\r", "hello"), []);
    // Growing text overwrites only blanks.
    assert_eq!(ops(9, 3, "hel\r", "\x1b[3Clo"), []);
    // Half of a wide character takes the other half with it.
    assert_eq!(ops(9, 3, "日\x1b[2G", "x"), [(Op::Overwrite, 0..1)]);
    // A line that wraps at the bottom scrolls.
    assert_eq!(ops(3, 2, "abc\r\ndef", "g"), [(Op::Scrollback, 0..1)]);
    // Insert mode pushes the last characters out.
    assert_eq!(
        ops(4, 2, "abcd\r\x1b[4h", "x"),
        [(Op::Overwrite, 0..1), (Op::InsertBlank, 0..1)]
    );
}

/// The origin of every character that was reported.
#[derive(Default)]
struct Reported(HashSet<u64>);

impl Observer for Reported {
    const OVERWRITE: bool = true;

    fn before(&mut self, _: Op, rows: Range<i32>, grid: &Grid<Cell>) {
        self.0.extend(drawn(grid, rows));
    }
}

fn drawn(grid: &Grid<Cell>, rows: Range<i32>) -> impl Iterator<Item = u64> {
    rows.flat_map(|line| &grid[Line(line)][..])
        .filter(|cell| !matches!(cell.c, ' ' | '\t'))
        .filter_map(origin)
}

/// Every character that was on the screen and is not there any more, nor in
/// the history, was reported while it still was.
#[test]
fn nothing_disappears_unreported() {
    for seed in seeds(60) {
        let mut noise = Noise(seed);
        let (mut cols, mut rows) = (2 + noise.below(30), 1 + noise.below(10));
        let mut tap = Tap::new(cols as u16, rows as u16, 5000, Reported::default()).with_origins();
        let mut before = HashSet::new();
        for step in 0..150 {
            let mut token = Vec::new();
            if noise.chance(3) {
                (cols, rows) = (2 + noise.below(30), 1 + noise.below(10));
                tap.resize(cols as u16, rows as u16);
            } else {
                noise.token(cols, rows, &mut token);
                tap.feed(&token);
            }
            let grid = tap.grid();
            let first = -(grid.history_size() as i32);
            let now: HashSet<u64> = drawn(grid, first..grid.screen_lines() as i32).collect();
            for lost in before.difference(&now) {
                assert!(
                    tap.observer().0.contains(lost),
                    "seed {seed} step {step}: byte {lost} gone after {:?}",
                    String::from_utf8_lossy(&token)
                );
            }
            before = now;
        }
    }
}

/// Everything about a grid that shows, colours included.
fn picture(tap: &Tap<Nothing>) -> String {
    let grid = tap.grid();
    let mut out = format!("{:?} {}", grid.cursor.point, grid.cursor.input_needs_wrap);
    for line in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        for cell in &grid[Line(line)][..] {
            out.push_str(&format!("{:?}{:?}{:?}", cell.c, cell.fg, cell.flags));
        }
    }
    out
}

#[test]
fn pieces_do_not_matter() {
    for seed in seeds(60) {
        let mut noise = Noise(seed);
        let (cols, rows) = (1 + noise.below(30), 1 + noise.below(10));
        let bytes = noise.stream(cols, rows, 100);
        let make = || Tap::new(cols as u16, rows as u16, 50, Nothing).holding_updates();
        let (mut whole, mut cut) = (make(), make());
        whole.feed(&bytes);
        for piece in noise.pieces(&bytes, 7) {
            cut.feed(piece);
        }
        assert_eq!(whole.unfinished(), cut.unfinished(), "seed {seed}");
        assert_eq!(picture(&whole), picture(&cut), "seed {seed}");
        assert_eq!(whole.shadow, cut.shadow, "seed {seed}");
    }
}

/// What herdr-core 0.1.13 shows for the same bytes, asked for with its own
/// `terminal.read`: the cases where the bare emulator does something else.
#[test]
fn it_behaves_as_the_core_does() {
    let full = "f".repeat(20);
    let cases = [
        // Half of a wide character never stays.
        ("が\x08\x1b[K", vec![""]),
        ("日本語です\x1b[1;4H\x1b[K", vec!["日"]),
        ("あいう\x1b[1;1H\x1b[Xえ", vec!["えいう"]),
        ("あいう\x1b[1;2H\x1b[X", vec!["  いう"]),
        ("あいう\x1b[1;2H\x1b[P", vec![" いう"]),
        ("日本語\x1b[1;3H\x1b[99P", vec!["日"]),
        ("あいう\x1b[1;2H\x1b[4hx", vec![" x いう"]),
        // A full row is cleared up to its last cell, and stays the row.
        (&format!("{full}\x1b[K"), vec![&full[1..]]),
        ("r1\r\nr2\r\nr3\x1b[2;1H\x1b[1J", vec!["", " 2", "r3"]),
        ("abc\r\ndef\x1b[Mx", vec!["abc", "x"]),
        ("abc\r\ndef\x1b[Lx", vec!["abc", "x", "def"]),
        ("\x1b[2;4r\x1b[2;1H\x1b[99Bx", vec!["", "", "", "x"]),
        ("\x1b[5;6r\x1b[6;1H\x1b[99Ax", vec!["", "", "", "", "x"]),
        ("p\x1b[?1047hq\x1b[?1047l", vec!["p"]),
        ("abc\x1b[?1048h\x1b[5;5H\x1b[?1048lx", vec!["abcx"]),
        ("p\x1b[?1049hq\x1b[?1049hr", vec!["  r"]),
        ("abc\x1b[?3h", vec!["abc"]),
        (
            "ab\x1b[?47h\x1b[5;5Hq\x1b[?47lx",
            vec!["ab", "", "", "", "     x"],
        ),
        ("p\x1b[?1047hq\x1b[?1049lx", vec!["x"]),
        (
            "\x1b[2;4r\x1b[?6h\x1b[4h\x1b(0\x1b[!pq\x1b[1;1Hy",
            vec!["y", "q"],
        ),
        ("\x1b[20ha\nb\x1bDc", vec!["a", "b", " c"]),
        ("a\r\nb\r\nc\x1b[H\x1b[2M", vec!["c"]),
        ("e\u{301}\x1b[2b", vec!["e\u{301}ee"]),
        ("a\x1bc\x1b[3bx", vec!["x"]),
        ("🇯🇵x", vec!["🇯🇵x"]),
        ("a \u{301}b", vec!["a b"]),
        ("\x1b[3g\x1b[?5W\tx", vec!["        x"]),
    ];
    for (bytes, expected) in cases {
        let mut tap = Tap::new(20, 6, 10, Nothing);
        tap.feed(bytes.as_bytes());
        let mut rows = text(tap.grid(), 0);
        while rows.len() > 1 && rows.last().is_some_and(String::is_empty) {
            rows.pop();
        }
        assert_eq!(rows, expected, "{bytes:?}");
    }
    let mut tap = Tap::new(20, 6, 10, Nothing);
    tap.feed(b"r1\r\nr2\x1b[2J");
    assert_eq!(tap.grid().history_size(), 0, "erased, not scrolled away");
    tap.feed(b"\x1b[Hr3\x1b[22J");
    assert_eq!(text(tap.grid(), -1)[..2], ["r3", ""]);

    let mut tap = Tap::new(20, 6, 10, Nothing);
    tap.feed("🇯🇵a\u{ad}b".as_bytes());
    tap.feed(b"\r\n\x80\xff\xe3\x81A");
    assert_eq!(text(tap.grid(), 0)[1], "\u{fffd}\u{fffd}\u{fffd}A");
    assert_eq!(tap.grid()[Line(0)][Column(6)].c, 'b', "4 + 1 + 1 columns");
}

/// Every printed cell names the bytes of its own character, through scrolling,
/// insertion, repetition and resizing; and origins change no text.
#[test]
fn origins_point_at_the_character() {
    for seed in seeds(60) {
        let mut noise = Noise(seed);
        let (mut cols, mut rows) = (2 + noise.below(30), 1 + noise.below(10));
        let mut plain = Tap::new(cols as u16, rows as u16, 50, Nothing);
        let mut tap = Tap::new(cols as u16, rows as u16, 50, Nothing).with_origins();
        let mut bytes = Vec::new();
        for _ in 0..8 {
            let more = noise.stream(cols, rows, 20);
            for piece in noise.pieces(&more, 40) {
                tap.feed(piece);
            }
            plain.feed(&more);
            bytes.extend(more);
            check_origins(&tap, &bytes, seed);
            assert_eq!(
                text(tap.grid(), 0),
                text(plain.grid(), 0),
                "text with and without origins, seed {seed}"
            );
            if noise.chance(20) {
                (cols, rows) = (2 + noise.below(30), 1 + noise.below(10));
                tap.resize(cols as u16, rows as u16);
                plain.resize(cols as u16, rows as u16);
                check_origins(&tap, &bytes, seed);
            }
        }
        // What waits is counted once it is applied.
        let waiting = tap.stream.as_ref().map_or(0, |stream| stream.partial());
        assert_eq!(tap.position() + waiting, bytes.len() as u64, "seed {seed}");
    }
}

fn check_origins(tap: &Tap<Nothing>, bytes: &[u8], seed: u64) {
    let grid = tap.grid();
    for line in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        for cell in &grid[Line(line)][..] {
            let Some(at) = origin(cell) else {
                // Only what was drawn as a blank, or by DECALN, has none.
                assert!(matches!(cell.c, ' ' | '\t' | 'E'), "seed {seed}: {cell:?}");
                continue;
            };
            let rest = &bytes[at as usize..];
            let drawn = String::from_utf8_lossy(&rest[..rest.len().min(4)]);
            let first = drawn.chars().next().unwrap_or(' ');
            let lines = ('`'..='~').contains(&first) || first == '_';
            let spacer = Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER;
            assert!(
                // A blank can be the rest of a wide character written over.
                cell.c == first
                    || matches!(cell.c, ' ' | '\t')
                    || lines
                    || cell.flags.intersects(spacer),
                "seed {seed}: {:?} at {at} is {first:?}",
                cell.c
            );
        }
    }
}

#[test]
fn an_origin_is_the_first_byte_of_its_character() {
    let mut tap = Tap::new(10, 3, 0, Nothing).with_origins();
    tap.feed("\x1b[31ma日\x1b[3Cb\x1b[2;1H=\x1b[3b".as_bytes());
    let row = |line: i32| -> Vec<Option<u64>> {
        let cells = &tap.grid()[Line(line)][..];
        cells.iter().take(7).map(origin).collect()
    };
    let (a, sun, b, equals) = (5, 6, 13, 20);
    assert_eq!(
        row(0),
        [Some(a), Some(sun), Some(sun), None, None, None, Some(b)]
    );
    // Repeated characters come from the one that was written.
    assert_eq!(
        row(1)[..5],
        [Some(equals), Some(equals), Some(equals), Some(equals), None]
    );
}

#[test]
fn offsets_survive_the_colours_that_hold_them() {
    let offsets = [0, 1, 0xff, 0x1_0000, 0xfeed_beef, (1 << 47) - 1];
    for (offset, coloured) in offsets.into_iter().zip([true, false].into_iter().cycle()) {
        let (fg, bg) = marks(offset, coloured);
        let cell = Cell {
            fg,
            bg,
            ..Cell::default()
        };
        assert_eq!(origin(&cell), Some(offset));
    }
}

#[test]
fn any_size_and_any_bytes() {
    for seed in seeds(10) {
        let mut noise = Noise(seed);
        let size = |noise: &mut Noise| -> (u16, u16) {
            match noise.below(8) {
                0 => (0, 0),
                1 => (1, 1),
                2 => (1, 40),
                3 => (4096, 2),
                4 => (3, 4096),
                _ => (1 + noise.below(200) as u16, 1 + noise.below(60) as u16),
            }
        };
        let (cols, rows) = size(&mut noise);
        let mut tap = Tap::new(cols, rows, noise.below(30), Seen::default()).holding_updates();
        for _ in 0..6 {
            let count = noise.below(80);
            let mut bytes = noise.stream(tap.cols(), tap.rows(), count);
            if noise.chance(50) {
                // Damage it: sequences that no generator thinks of.
                for _ in 0..bytes.len() / 20 {
                    let at = noise.below(bytes.len());
                    bytes[at] = noise.next() as u8;
                }
            }
            tap.feed(&bytes);
            if noise.chance(60) {
                let (cols, rows) = size(&mut noise);
                tap.resize(cols, rows);
            }
            if noise.chance(20) {
                tap.end_sync();
            }
            tap.with_primary(|_| ());
        }
        tap.restart();
        assert!(text(tap.grid(), 0).iter().all(String::is_empty));
    }
}

#[test]
fn sizes_are_kept_within_bounds() {
    let tap = Tap::new(u16::MAX, u16::MAX, usize::MAX, Nothing);
    assert_eq!((tap.cols(), tap.rows()), (4096, 256));
    let tap = Tap::new(0, 0, 0, Nothing);
    assert_eq!((tap.cols(), tap.rows()), (2, 1));
}

#[test]
fn endless_sequences_do_not_fill_the_memory() {
    let endless: [&[u8]; 4] = [b"\x1b]2;", b"\x1b[1", b"\x1b_", b"\x1bPq"];
    for start in endless {
        let mut tap = Tap::new(80, 24, 0, Nothing).holding_updates();
        tap.feed(start);
        for _ in 0..200 {
            tap.feed(&[b'1'; 10_000]);
        }
        assert!(tap.unfinished().len() <= 8 << 10, "{start:?}");
        tap.feed(b"\x1b\\\x1b[mok");
        assert_eq!(text(tap.grid(), 0)[0], "ok");
        assert!(tap.title().is_none_or(|title| title.len() <= MAX_TITLE));
    }
}

#[test]
fn a_cell_and_the_title_stack_stay_small() {
    let mut tap = Tap::new(80, 24, 0, Nothing);
    tap.feed(b"e");
    tap.feed("\u{301}".repeat(100_000).as_bytes());
    let marks = tap.grid()[Line(0)][Column(0)].zerowidth();
    assert_eq!(marks.map(<[char]>::len), Some(MAX_MARKS));
    for _ in 0..5000 {
        // Keyboard modes without end make the bare emulator panic.
        tap.feed(b"\x1b[22t\x1b[>1u");
    }
    assert_eq!(tap.shadow().titles.len(), MAX_TITLES);
}

#[test]
fn an_update_shows_when_it_ends() {
    let mut tap = Tap::new(20, 3, 0, Nothing).holding_updates();
    tap.feed(b"old\x1b[?2026h\r\x1b[Kne");
    assert!(tap.sync_pending());
    assert_eq!(text(tap.grid(), 0)[0], "old");
    // The end may arrive in two pieces.
    tap.feed(b"w\x1b[?20");
    assert_eq!(text(tap.grid(), 0)[0], "old");
    tap.feed(b"26l!");
    assert!(!tap.sync_pending());
    assert_eq!(text(tap.grid(), 0)[0], "new!");
    assert_eq!(tap.syncs(), 1);

    // One that never ends is shown when its owner says so,
    tap.feed(b"\x1b[?25;2026hlate");
    assert_eq!(text(tap.grid(), 0)[0], "new!");
    tap.end_sync();
    assert_eq!(text(tap.grid(), 0)[0], "new!late");
    // and at 2 MiB in any case.
    tap.feed(b"\x1b[?2026h\r\x1b[K");
    tap.feed(&vec![0; 2 << 20]);
    assert_eq!(text(tap.grid(), 0)[0], "");
}

#[test]
fn without_holding_an_update_shows_at_once() {
    let mut tap = Tap::new(20, 3, 0, Nothing);
    tap.feed(b"old\x1b[?2026h\rnew");
    assert!(!tap.sync_pending());
    assert_eq!(text(tap.grid(), 0)[0], "new");
}

#[test]
fn reading_the_primary_screen_changes_nothing() {
    let mut tap = Tap::new(20, 3, 5, Nothing);
    tap.feed(b"shell\x1b[?1049h\x1b[2;2Hvim\x1b7");
    let shell = tap.with_primary(|grid| text(grid, 0));
    assert_eq!(shell[0], "shell");
    assert_eq!(text(tap.grid(), 0)[1], " vim");
    tap.feed(b"\x1b[H\x1b8!");
    assert_eq!(text(tap.grid(), 0)[1], " vim!");
    tap.feed(b"\x1b[?1049l$");
    assert_eq!(text(tap.grid(), 0)[0], "shell$");
}
