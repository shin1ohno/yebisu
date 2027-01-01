use super::*;
use sheprd_client::protocol::FrameData;
use sheprd_terminal::{Emulator, Size as EmulatorSize};

/// What the app's own emulator shows after reading `bytes`.
fn viewer(cols: u16, rows: u16, bytes: &[u8]) -> Emulator {
    let size = EmulatorSize::new(cols, rows).unwrap_or_else(|e| panic!("{e}"));
    let mut emulator = Emulator::new(size, HISTORY);
    emulator.feed(bytes);
    emulator
}

fn symbols(cells: &[CellData]) -> Vec<&str> {
    cells.iter().map(|cell| cell.symbol.as_str()).collect()
}

fn same_view(screen: &Screen, frame: &FrameData) {
    let mut links = Vec::new();
    let cells = screen.cells(&mut links);
    let soft_wrap = !sheprd_terminal::SOFT_WRAP;
    for (index, (own, theirs)) in cells.iter().zip(&frame.cells).enumerate() {
        let theirs = CellData {
            modifier: theirs.modifier & soft_wrap,
            hyperlink: own.hyperlink,
            ..theirs.clone()
        };
        assert_eq!(*own, theirs, "cell {index}");
    }
    assert_eq!(links, frame.hyperlinks);
    let own = screen.cursor().map(|c| (c.x, c.y, c.visible, c.shape));
    let theirs = frame.cursor.as_ref();
    assert_eq!(own, theirs.map(|c| (c.x, c.y, c.visible, c.shape)));
}

const PROGRAM: &str = "one\r\n\x1b[1;3;38;2;1;2;3mbold あ漢字\x1b[0m\x1b[44m bar \x1b[0m\r\n\
    \x1b[4:3mcurly\x1b[0m e\u{301}👩\u{200d}💻\r\n\x1b]8;;https://example.com/a\x1b\\link\x1b]8;;\x1b\\ \
    0123456789012345678901234567890123456789\r\nlast\x1b[5 q";

#[test]
fn cells_and_cursor_are_what_the_apps_emulator_makes_of_the_same_bytes() {
    let mut screen = Screen::new(24, 12);
    screen.feed(PROGRAM.as_bytes());
    same_view(&screen, &viewer(24, 12, PROGRAM.as_bytes()).frame());
}

#[test]
fn a_paint_brings_a_viewer_to_the_same_screen_history_and_modes() {
    for ending in [
        "",
        "\r\n\x1b[?2004h\x1b[>11u$ ",
        // The cursor waits behind a full row.
        "\r\n012345678901234567890123",
        "\r\n0123456789012345678901あ",
        "\x1b[?1049h\x1b[2;3Heditor\x1b[?25l",
    ] {
        let mut screen = Screen::new(24, 5);
        screen.feed(format!("{PROGRAM}{ending}").as_bytes());
        let mut emulator = viewer(24, 5, &screen.paint(HISTORY));
        same_view(&screen, &emulator.frame());
        let modes = emulator.modes();
        assert_eq!(modes.alt_screen, screen.alternate(), "{ending:?}");
        assert_eq!(modes.reports_every_key(), screen.reports_keys());
        if !screen.alternate() {
            assert_eq!(emulator.scroll_metrics().history, screen.history());
        }
        // Both go on alike.
        screen.feed("次x".as_bytes());
        emulator.feed("次x".as_bytes());
        same_view(&screen, &emulator.frame());
    }
}

/// The app reads that the reports ended after the host sent it, so what it
/// sent just before is still a report.
#[test]
fn key_reports_count_while_asked_for_and_a_moment_longer() {
    let mut screen = Screen::new(20, 4);
    let before = Instant::now();
    assert!(!screen.reads_reports(before));
    screen.feed(b"\x1b[>11u");
    assert!(screen.reads_reports(before + 2 * LATE_REPORTS));
    screen.feed(b"\x1b[<u");
    assert!(!screen.reports_keys() && screen.reads_reports(before));
    screen.feed(b"$ ");
    assert!(screen.reads_reports(before));
    assert!(!screen.reads_reports(Instant::now() + LATE_REPORTS));
}

#[test]
fn a_paint_carries_at_most_the_history_asked_for() {
    let mut screen = Screen::new(20, 4);
    for line in 0..30 {
        screen.feed(format!("line {line}\r\n").as_bytes());
    }
    assert_eq!(screen.history(), 27);
    let emulator = viewer(20, 4, &screen.paint(10));
    assert_eq!(emulator.scroll_metrics().history, 10);
    same_view(&screen, &emulator.frame());
}

#[test]
fn a_wide_character_takes_two_cells_and_wraps_whole() {
    let mut screen = Screen::new(5, 3);
    screen.feed("abcdあe".as_bytes());
    let cells = screen.cells(&mut Vec::new());
    assert_eq!(symbols(&cells[..5]), ["a", "b", "c", "d", " "]);
    assert_eq!(symbols(&cells[5..10]), ["あ", "", "e", " ", " "]);
    assert!(cells[6].skip && !cells[5].skip);
    screen.resize(10, 3);
    assert_eq!(screen.text()[0], "abcdあe");
}

#[test]
fn the_view_scrolls_into_the_history_and_the_cursor_leaves_it() {
    let mut screen = Screen::new(10, 3);
    screen.feed(b"0\r\n1\r\n2\r\n3\r\n4");
    assert_eq!((screen.history(), screen.offset()), (2, 0));
    let before = screen.content();
    screen.scroll(1);
    assert_eq!(screen.offset(), 1);
    assert_eq!(symbols(&screen.cells(&mut Vec::new())[..1]), ["1"]);
    screen.scroll_to(99);
    assert_eq!((screen.offset(), screen.cursor()), (2, None));
    assert_eq!(screen.content(), before, "a scroll changes no content");
    screen.scroll_to(0);
    assert!(screen.cursor().is_some());
}

#[test]
fn search_finds_every_match_with_its_columns() {
    let mut screen = Screen::new(12, 2);
    screen.feed("needle\r\nあneedle x\r\nneedleneedle".as_bytes());
    let found: Vec<_> = (screen.search("needle").iter())
        .map(|range| (range.start.row, range.start.col, range.end.col))
        .collect();
    assert_eq!(found, [(0, 0, 5), (1, 2, 7), (2, 0, 5), (2, 6, 11)]);
    assert_eq!(screen.search("あ")[0].end.col, 1);
    assert!(screen.search("").is_empty() && screen.search("none").is_empty());
}

#[test]
fn an_address_is_found_whole_over_the_rows_it_wraps_into() {
    let mut screen = Screen::new(20, 6);
    screen.feed("見て https://a.example/one?x=1. 次\r\nplain".as_bytes());
    let regions = [(0, 5, 19), (1, 0, 9)];
    assert_eq!(screen.address_at(0, 7), regions);
    assert_eq!(screen.address_at(1, 3), regions);
    // The full stop, the words around it and other lines are no address.
    for (row, column) in [(1, 10), (0, 0), (1, 12), (2, 1), (5, 5), (9, 0)] {
        assert!(screen.address_at(row, column).is_empty(), "{row}:{column}");
    }
}
