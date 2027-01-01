use super::*;

const WIDTH: u16 = 12;

/// A pane of `rows` one column in, between columns of another pane.
fn cells(rows: &[&str]) -> Vec<CellData> {
    let mut cells = Vec::new();
    for row in rows {
        let mut line: Vec<String> = vec!["|".into()];
        for c in row.chars() {
            line.push(c.to_string());
            if unicode_width::UnicodeWidthChar::width(c) == Some(2) {
                line.push(String::new());
            }
        }
        line.resize(usize::from(WIDTH) - 1, " ".into());
        line.push("|".into());
        cells.extend(line.into_iter().map(|symbol| CellData {
            symbol,
            fg: 0,
            bg: 0,
            modifier: 0,
            skip: false,
            hyperlink: None,
        }));
    }
    cells
}

/// Rows 10 and on are drawn, of 20.
fn screen(cells: &[CellData]) -> Screen<'_> {
    Screen {
        cells,
        width: WIDTH,
        rect: SurfaceRect {
            x: 1,
            y: 0,
            width: WIDTH - 2,
            height: (cells.len() / usize::from(WIDTH)) as u16,
        },
        top: 10,
        rows: 0..20,
    }
}

fn walk(screen: &Screen, from: Place, key: Key) -> Place {
    let (row, land) = screen
        .step(key, from, from.1)
        .unwrap_or_else(|| panic!("{key:?} moves nothing"));
    assert!(screen.draws(row), "{key:?} left the screen: {row}");
    (row, screen.land(row, land))
}

#[test]
fn issue_1287_the_cursor_moves_by_whole_characters() {
    let cells = cells(&["a日本😀b"]);
    let screen = screen(&cells);
    let mut at = (10, 1);
    let mut seen = Vec::new();
    for _ in 0..4 {
        at = walk(&screen, at, Key::Right);
        seen.push(at.1 - 1);
    }
    assert_eq!(seen, [1, 3, 5, 7]);
    assert_eq!(screen.glyph((10, 6)), 6..8);
    for _ in 0..6 {
        at = walk(&screen, at, Key::Left);
    }
    assert_eq!(at, (10, 1), "left of the pane");
    // The right edge is the pane's, not the frame's.
    for _ in 0..20 {
        at = walk(&screen, at, Key::Right);
    }
    assert_eq!(at, (10, 10));
}

#[test]
fn issue_1287_words_lines_and_rows() {
    let cells = cells(&["  ab: 日本", "", "x", "日本日本日"]);
    let screen = screen(&cells);
    let steps = |from: Place, key: Key, count: usize| {
        let mut at = from;
        let mut seen = Vec::new();
        for _ in 0..count {
            at = walk(&screen, at, key);
            seen.push(at);
        }
        seen
    };
    // An empty row stops w and b.
    let forward = steps((10, 1), Key::Word, 5);
    assert_eq!(forward, [(10, 3), (10, 5), (10, 7), (11, 1), (12, 1)]);
    let back = steps((12, 1), Key::WordBack, 4);
    assert_eq!(back, [(11, 1), (10, 7), (10, 5), (10, 3)]);
    let further = screen.step(Key::WordBack, (10, 3), 3);
    assert_eq!(further, Some((9, Land::LastWord)));
    assert_eq!(steps((10, 1), Key::WordEnd, 3), [(10, 4), (10, 5), (10, 9)]);
    assert_eq!(walk(&screen, (10, 9), Key::LineStart), (10, 1));
    assert_eq!(walk(&screen, (10, 9), Key::FirstText), (10, 3));
    assert_eq!(walk(&screen, (13, 1), Key::LineEnd), (13, 9));
    assert_eq!(walk(&screen, (11, 4), Key::LineEnd), (11, 1));
    // Between rows the column stays, on the start of a character.
    assert_eq!(walk(&screen, (12, 4), Key::Down), (13, 3));
}

#[test]
fn issue_1287_steps_out_of_the_drawn_rows_name_a_row_of_the_pane() {
    let cells = cells(&["one", "two", "end"]);
    let screen = screen(&cells);
    let to = |key, at| screen.step(key, at, 4).map(|(row, _)| row);
    let page = |down, half| Key::Page { down, half };
    assert_eq!(to(Key::Up, (10, 1)), Some(9));
    assert_eq!(to(Key::Top, (12, 1)), Some(0));
    assert_eq!(to(Key::Bottom, (10, 1)), Some(19));
    assert_eq!(to(page(true, false), (12, 1)), Some(15));
    assert_eq!(to(page(false, true), (12, 1)), Some(11));
    assert_eq!(to(Key::Word, (12, 1)), Some(13));
    // A screen without a history stays on it.
    let still = Screen {
        rows: 10..13,
        ..screen
    };
    let to = |key, at| still.step(key, at, 4);
    assert_eq!(to(Key::Up, (10, 1)), Some((10, Land::Column(4))));
    assert_eq!(to(Key::Bottom, (10, 1)), Some((12, Land::FirstText)));
    assert_eq!(to(Key::Word, (12, 1)), Some((12, Land::Column(3))));
    assert_eq!(to(Key::WordBack, (10, 1)), Some((10, Land::Column(1))));
}
