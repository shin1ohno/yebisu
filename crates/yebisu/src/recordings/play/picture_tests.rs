use super::*;
use yebisu_recall::{model::Event, screen::Screen};

fn shown(cols: u16, rows: u16, output: &str) -> FrameData {
    let mut screen = Screen::new(cols, rows);
    screen.apply(&Event::Output(output.as_bytes().to_vec()));
    frame(&screen.frame())
}

fn marked(frame: &FrameData, quote: &str) -> Vec<(u16, u16, u16)> {
    let marks = marks(frame, quote);
    let one = |mark: &Mark| (mark.row, mark.columns.start, mark.columns.end);
    marks.iter().map(one).collect()
}

#[test]
fn colours_styles_and_the_cursor_are_the_painters() {
    let frame = shown(
        8,
        2,
        "\x1b[1;31ma\x1b[0;7;9mb\x1b[0;4;38;5;200mc\x1b[0;48;2;1;2;3md\x1b[0m夜\x1b[4 q",
    );
    let cells: Vec<_> = frame.cells[..7]
        .iter()
        .map(|cell| {
            (
                cell.symbol.as_str(),
                cell.fg,
                cell.bg,
                cell.modifier,
                cell.skip,
            )
        })
        .collect();
    let expected = [
        ("a", 2, 0, 1, false),
        ("b", 0, 0, (1 << 6) | (1 << 8), false),
        ("c", INDEXED | 200, 0, 1 << 3, false),
        ("d", 0, RGB | 0x01_02_03, 0, false),
        ("夜", 0, 0, 0, false),
        ("", 0, 0, 0, true),
        (" ", 0, 0, 0, false),
    ];
    assert_eq!(cells, expected);
    let cursor = frame.cursor.map(|at| (at.x, at.y, at.visible, at.shape));
    assert_eq!(cursor, Some((6, 0, true, 4)));
    assert_eq!((frame.width, frame.height, frame.cells.len()), (8, 2, 16));
}

/// The emulator of the live terminal draws the same cells from the same bytes.
#[test]
fn a_replayed_screen_looks_like_the_live_one() {
    let output = "\x1b[1;3;31mred\x1b[0m \x1b[7m逆\x1b[0m \x1b[2;9mold\x1b[0m\r\n\
                  \x1b[38;5;99;48;5;12mindexed\x1b[0m a long line that the terminal wraps\r\n\
                  \x1b[4:3mcurly\x1b[0m \x1b[6 q\x1b[?25l";
    let size = sheprd_terminal::Size::new(20, 6).unwrap_or_else(|error| panic!("{error}"));
    let mut live = sheprd_terminal::Emulator::new(size, 100);
    live.feed(output.as_bytes());
    let mut live = live.frame();
    let mut ours = shown(20, 6, output);
    // The first sixteen colours have two numbers that look the same.
    let same = |color: &mut u32| {
        if (INDEXED..INDEXED + 16).contains(color) {
            *color = *color - INDEXED + 1;
        }
    };
    for cell in live.cells.iter_mut().chain(&mut ours.cells) {
        same(&mut cell.fg);
        same(&mut cell.bg);
    }
    assert_eq!(ours.cells, live.cells);
    let place = |frame: &FrameData| frame.cursor.as_ref().map(|at| (at.x, at.y, at.visible));
    assert_eq!(place(&ours), place(&live));
}

#[test]
fn a_quote_is_marked_wherever_it_was_drawn() {
    let frame = shown(10, 4, "│ ok  夜中 │\r\n  tests 12\r\n  passed");
    assert_eq!(marked(&frame, "夜"), [(0, 6, 8)]);
    assert_eq!(marked(&frame, "OK 夜中"), [(0, 2, 10)]);
    // Across rows, without the blanks around it.
    assert_eq!(marked(&frame, "12 passed"), [(2, 8, 10), (3, 2, 8)]);
    assert_eq!(
        marked(&frame, "s"),
        [(2, 4, 5), (2, 6, 7), (3, 4, 5), (3, 5, 6)]
    );
    assert!(marked(&frame, "nothing").is_empty());
    assert!(marked(&frame, " \n│").is_empty());
}

#[test]
fn a_screen_full_of_a_quote_has_a_limited_number_of_marks() {
    let frame = shown(80, 24, &"a".repeat(80 * 24));
    assert_eq!(marks(&frame, "a").len(), MAX_MARKS);
}
