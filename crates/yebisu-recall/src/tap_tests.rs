use super::{
    noise::{Noise, seeds},
    state::{assert_same, state},
    *,
};
use alacritty_terminal::{grid::Grid, index::Point};
use std::collections::HashSet;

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

#[test]
fn pieces_do_not_matter() {
    for seed in seeds(60) {
        let mut noise = Noise(seed);
        let (cols, rows) = (1 + noise.below(30), 1 + noise.below(10));
        let make = || Tap::new(cols as u16, rows as u16, 50, Nothing).holding_updates();
        let (mut whole, mut cut) = (make(), make());
        for step in 0..4 {
            let bytes = noise.stream(cols, rows, 30);
            whole.feed(&bytes);
            for piece in noise.pieces(&bytes, 7) {
                cut.feed(piece);
            }
            assert_same(&mut whole, &mut cut, &format!("seed {seed} step {step}"));
        }
    }
}

/// `CSI 300 b` gives what 300 times `CSI b` gives: on any screen, in any mode.
#[test]
fn repeating_at_once_is_repeating_one_by_one() {
    for seed in seeds(150) {
        let mut noise = Noise(seed);
        let (cols, rows) = (2 + noise.below(20), 1 + noise.below(6));
        // Rows, more than fit on the screen and in its history.
        let (history, longest) = (noise.below(8), cols * 40);
        let make = || Tap::new(cols as u16, rows as u16, history, Nothing);
        let (mut once, mut often) = (make(), make());
        for step in 0..12 {
            let mut bytes = noise.stream(cols, rows, 6);
            // Ends whatever is open, and prints something.
            bytes.extend(b"\x18");
            for (percent, setting) in [(20, "\x1b[4h"), (20, "\x1b[?7l"), (30, "\x1b[?7h")] {
                if noise.chance(percent) {
                    bytes.extend(setting.as_bytes());
                }
            }
            bytes.extend(if noise.chance(40) { "日" } else { "x" }.as_bytes());
            let count = 1 + noise.below(longest);
            once.feed(&[&bytes, format!("\x1b[{count}b").as_bytes()].concat());
            often.feed(&[bytes, b"\x1b[b".repeat(count)].concat());
            let when = format!("seed {seed} step {step}: {count} times on {cols}x{rows}");
            assert_same(&mut once, &mut often, &when);
        }
    }
}

/// A few bytes can ask for 65535 characters. They are written in rows, and no
/// more of them than there is room for.
#[test]
fn a_few_bytes_do_not_print_for_long() {
    let settings = [
        ("", 300),
        ("\x1b[4h", 300),
        ("\x1b[?7l", 300),
        ("\x1b[2;5r\x1b[5H", 300),
        // Below the region nothing scrolls, and rows are written one by one.
        ("\x1b[1;5r\x1b[9H", 700),
    ];
    for (setting, most) in settings {
        for character in ["x", "日"] {
            for (cols, rows) in [(200, 120), (2, 1)] {
                let mut tap = Tap::new(cols, rows, 200, Seen::default());
                tap.feed(setting.as_bytes());
                let before = tap.printed;
                tap.feed(format!("{character}\x1b[65535b").as_bytes());
                let printed = tap.printed - before;
                let when = format!("{setting:?} {character} {cols}");
                assert!(printed <= most, "{when}: {printed}");
            }
        }
    }
}

/// What herdr-core 0.1.13 shows for the same bytes, asked for with its own
/// `terminal.read`: the cases where the bare emulator does something else.
#[test]
fn it_behaves_as_the_core_does() {
    let full = "f".repeat(20);
    let crowd = "e".repeat(19);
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
        // Without tabs, back to the first column; on, to the last one.
        ("abc\x1b[3g\x1b[Zx", vec!["xbc"]),
        ("\x1b[3g\x1b[9Ix", vec!["                   x"]),
        // `CSI b` has one number, and 0 is 1. With two, nothing happens.
        ("x\x1b[0b\x1b[2;3b\x1b[2:3b\x1b[?2by", vec!["xxy"]),
        ("abcd日e\x1b[Hx\x1b[4b", vec!["xxxxx e"]),
        ("e\x1b[?7l\x1b[18bが\x1b[?7h\x1b[2b", vec![&crowd, "がが"]),
        // Down and right are not kept inside the scroll region, and 0 is 0.
        ("\x1b[1;2r\x1b[2;1H\x1b[2ex", vec!["", "", "", "x"]),
        ("a\x1b[0ab\x1b[2ac\x1b[0ed", vec!["ab  cd"]),
        ("a\r\nb\x1b[22Jx", vec!["x"]),
        ("a\x1b[4;3H\x1b[22Jx", vec!["", "", "  x"]),
        ("\x1b[4;3H\x1b[22Jx", vec!["", "", "", "  x"]),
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
    // After a full row the next character goes to the next one. What forgets
    // that, and what does not:
    let next_row = [
        "",
        "\x1b[!p",
        "\x1b[3J",
        "\x1bM",
        "\x1b[T",
        "\x1b[S",
        "\x1b7\x1b8",
        "\x1b[?47h\x1b[?47l",
        "\x1b[?1047h\x1b[?47l",
        "\x1b[?1049h\x1b[?1049l",
        "\x1b[?7l\x1b[?7h",
    ];
    let same_row = [
        "\x1b[K",
        "\x1b[J",
        "\x1b[1J",
        "\x1b[2J",
        "\x1b[X",
        "\x1b[P",
        "\x1b[@",
        "\x1b[C",
        "\x1b[A",
        "\x1b[?1047h\x1b[?1047l",
        "\x1b[?47h\x1b[?1047l",
        "\x1b[20G",
        "\x1b[a",
    ];
    let cases = (next_row.map(|bytes| (bytes, (1, 1))).into_iter())
        .chain(same_row.map(|bytes| (bytes, (0, 19))));
    for (bytes, (line, column)) in cases {
        let mut tap = Tap::new(20, 6, 10, Nothing);
        tap.feed(format!("{full}{bytes}x").as_bytes());
        let place = Point::new(Line(line), Column(column));
        assert_eq!(tap.grid().cursor.point, place, "{bytes:?}");
    }
    // Without wrapping, a wide character does not go over the edge, and it
    // does not make the next one wrap.
    let mut tap = Tap::new(20, 6, 10, Nothing);
    tap.feed(format!("\x1b[?7l{crowd}が\x1b[?7hz").as_bytes());
    assert_eq!(
        text(tap.grid(), 0)[..2],
        [format!("{crowd}z"), String::new()]
    );

    let mut tap = Tap::new(20, 6, 10, Nothing);
    tap.feed(b"r1\r\nr2\x1b[2J");
    assert_eq!(tap.grid().history_size(), 0, "erased, not scrolled away");
    tap.feed(b"\x1b[Hr3\x1b[22J");
    assert_eq!(text(tap.grid(), -1)[..2], ["r3", ""]);
    // Nothing on it: nothing moves.
    tap.feed(b"\x1b[22J");
    assert_eq!(tap.grid().history_size(), 1);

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
        for step in 0..12 {
            let more = noise.stream(cols, rows, 20);
            for piece in noise.pieces(&more, 40) {
                tap.feed(piece);
            }
            plain.feed(&more);
            bytes.extend(more);
            check_origins(&tap, &bytes, seed);
            assert_same_text(&tap, &plain, &format!("seed {seed} step {step}"));
            if noise.chance(50) {
                (cols, rows) = (2 + noise.below(30), 1 + noise.below(10));
                tap.resize(cols as u16, rows as u16);
                plain.resize(cols as u16, rows as u16);
                check_origins(&tap, &bytes, seed);
                assert_same_text(&tap, &plain, &format!("seed {seed} step {step}, resized"));
            }
        }
        // What waits is counted once it is applied.
        let waiting = tap.stream.as_ref().map_or(0, |stream| stream.partial());
        assert_eq!(tap.position() + waiting, bytes.len() as u64, "seed {seed}");
    }
}

/// Nor does one that found no room lend its place in the output to another.
#[test]
fn a_repeated_character_has_its_own_origin() {
    let bytes = "\x1b[?7labcdが\x1b[H\x1b[2b".as_bytes();
    let mut tap = Tap::new(5, 2, 0, Nothing).with_origins();
    tap.feed(bytes);
    let row = &tap.grid()[Line(0)];
    let drawn = [0, 2, 4].map(|column| (row[Column(column)].c, origin(&row[Column(column)])));
    // `ESC [ ? 7 l` and four letters.
    assert_eq!(drawn, [('が', Some(9)), ('が', Some(9)), (' ', None)]);
}

/// The history that a taller screen pulls in moves the saved cursor with it,
/// once, whether or not anybody looked at the hidden screen before.
#[test]
fn a_resize_moves_the_hidden_saved_cursor_once() {
    for look in [false, true] {
        let mut tap = Tap::new(17, 2, 50, Nothing);
        // Three rows, of which one is in the history. Joining them again moves
        // the cursor away from the place that was saved.
        tap.feed(format!("{}\x1b[H\x1b7\x1b[?47h", "x".repeat(42)).as_bytes());
        if look {
            tap.with_primary(|_| ());
        }
        tap.resize(18, 6);
        tap.feed(b"\x1b[?1049l");
        let place = Point::new(Line(1), Column(0));
        assert_eq!(tap.grid().cursor.point, place, "{look}");
    }
}

/// Rows end up where they do without origins, those in the history as well.
fn assert_same_text(tap: &Tap<Nothing>, plain: &Tap<Nothing>, when: &str) {
    let all = |tap: &Tap<Nothing>| text(tap.grid(), -(tap.grid().history_size() as i32));
    assert_eq!(all(tap), all(plain), "{when}");
    assert_eq!(tap.grid().cursor.point, plain.grid().cursor.point, "{when}");
}

/// What `Term` does with a blank depends on its colours, and with origins the
/// colours are something else: half a wide character erased, then cut off.
#[test]
fn a_blank_without_an_origin_wraps_as_it_would_without_origins() {
    for pen in ["", "\x1b[31m", "\x1b[44m", "\x1b[31;44m"] {
        for erase in ["\x1b[K", "\x1b[X", "\x1b[P", "\x1b[@", "\x1b[J"] {
            for width in 2..12 {
                let make = || Tap::new(20, 4, 20, Nothing);
                let (mut tap, mut plain) = (make().with_origins(), make());
                let bytes = format!("{pen}0074 、 「\x1b[1;10H\x1b[m{erase}\x1b[4;1H");
                for tap in [&mut tap, &mut plain] {
                    tap.feed(bytes.as_bytes());
                    tap.resize(width, 9);
                }
                assert_same_text(&tap, &plain, &format!("{bytes:?} at {width}"));
            }
        }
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
    let sides = [false, true];
    let pens = sides.map(|fg| sides.map(|bg| Pen { fg, bg })).concat();
    for offset in [0, 1, 0xff, 0x1_0000, 0xfeed_beef, (1 << 46) - 1] {
        for pen in &pens {
            let (fg, bg) = marks(offset, *pen);
            let cell = Cell {
                fg,
                bg,
                ..Cell::default()
            };
            assert_eq!((origin(&cell), Pen::in_mark(&cell)), (Some(offset), *pen));
        }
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
        let mut blank = tap.like().holding_updates();
        assert_eq!(state(&mut tap), state(&mut blank), "seed {seed}");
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
        assert!(tap.title().is_none_or(|title| title.len() <= 4096));
    }
}

#[test]
fn a_cell_and_the_title_stack_stay_small() {
    let mut tap = Tap::new(80, 24, 0, Nothing);
    tap.feed(b"e");
    tap.feed("\u{301}".repeat(100_000).as_bytes());
    let marks = tap.grid()[Line(0)][Column(0)].zerowidth();
    assert_eq!(marks.map(<[char]>::len), Some(30));
    for _ in 0..5000 {
        // Keyboard modes without end make the bare emulator panic.
        tap.feed(b"\x1b[22t\x1b[>1u");
    }
    assert_eq!(tap.shadow().titles.len(), 32);
}

/// `Term` allocates 1000 rows when the first one scrolls away: 5 MB at 200
/// columns, for each terminal.
#[test]
fn rows_that_nobody_needs_are_given_back() {
    let rows = |tap: &Tap<Nothing>| format!("{:?}", tap.grid()).matches("Row {").count();
    let mut tap = Tap::new(4, 3, 5, Nothing);
    tap.feed(b"\n\n\n\n");
    assert!(rows(&tap) > 500, "this test sees them");
    tap.feed(b"\n\n\n\n\n\n");
    assert_eq!(rows(&tap), 8);
    tap.resize(4, 4);
    tap.feed(b"\n\n\n\n\n\n\n");
    assert_eq!(rows(&tap), 9);
    // The alternate screen has no history and needs none.
    tap.feed(b"\x1b[?1049h\n\n\n\n\n\n\n\x1b[?1049l");
    assert_eq!(rows(&tap), 9);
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

/// Half of a wide character, cut at the edge of a full screen that got narrower.
#[test]
fn a_letter_over_half_of_a_wide_character_takes_no_other_along() {
    let shown = |tap: &mut Tap<Nothing>| {
        tap.feed("\x1b[?1049h\x1b[H\u{65e5}\u{672c}\u{65e5}".as_bytes());
        tap.resize(5, 2);
        tap.feed(b"\x1b[1;3Hpas");
        text(tap.grid(), 0)[0].clone()
    };
    let mut plain = Tap::new(6, 2, 0, Nothing);
    assert_eq!(shown(&mut plain), "\u{65e5}p s", "what `Term` does");
    let mut keeps = Tap::new(6, 2, 0, Nothing).with_origins().keeping_letters();
    assert_eq!(shown(&mut keeps), "\u{65e5}pas");
}
