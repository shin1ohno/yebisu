//! The judge lays a printed text out by itself (`selects`). Here it has to
//! agree with the terminal: a drag over every word of every block, as the cells
//! of the pane have it, passes at every width.
use super::{arrange::Greeting, pane::Pane, shell::print};
use yebisu_check::{
    catalog::Catalog,
    event::{Cell, Cells, Event, Pointer, Spot, TouchPhase},
    session::{Session, Standing},
};

const WIDTHS: [u16; 4] = [54, 80, 122, 163];
const NAMES: [&str; 5] = ["emoji", "mixed", "numbers", "path", "wide"];

/// A word on the screen: its text, and its row with the first and last column.
struct Word {
    text: String,
    place: (u16, u16, u16),
}

/// The words of the rows from `first` to before `end`, from the pane's cells.
fn words(pane: &Pane, first: u16, end: u16) -> Vec<Word> {
    let columns = usize::from(pane.screen.cols());
    let cells = pane.screen.cells(&mut Vec::new());
    let mut words: Vec<Word> = Vec::new();
    for row in first..end {
        let start = usize::from(row) * columns;
        let mut open = false;
        for (column, cell) in (0..).zip(&cells[start..start + columns]) {
            if cell.skip {
                // The second cell of the character before it.
                if let Some(word) = words.last_mut().filter(|_| open) {
                    word.place.2 = column;
                }
            } else if cell.symbol.trim().is_empty() {
                open = false;
            } else if let Some(word) = words.last_mut().filter(|_| open) {
                word.text.push_str(&cell.symbol);
                word.place.2 = column;
            } else {
                let text = cell.symbol.clone();
                let place = (row, column, column);
                words.push(Word { text, place });
                open = true;
            }
        }
    }
    words
}

fn drag(block: &str, spot: &Spot, word: &Word) -> (Standing, String) {
    let catalog = serde_json::json!({"id": "c",
        "stages": [{"id": "s", "title": "s", "setup": []}],
        "gestures": [{"id": "g", "stage": "s", "title": "g", "steps": ["."], "seconds": 5,
            "claims": [{"items": ["i/1"], "say": "x", "source": "hand",
                "checks": [{"check": "selects", "pointer": "finger", "block": block}]}]}]});
    let catalog = Catalog::parse(&catalog.to_string()).unwrap_or_else(|e| panic!("{e}"));
    let mut session = Session::new(catalog, 0);
    let (row, first, last) = word.place;
    let touch = |phase, column| Event::Touch {
        phase,
        pointer: Pointer::Finger,
        x: 0.0,
        y: 0.0,
        cell: Some(Cell {
            pane: spot.pane.clone(),
            row,
            column,
        }),
        button: None,
        on: None,
    };
    let host = Event::Host {
        host: "h1".into(),
        did: "block".into(),
        spot: Some(spot.clone()),
    };
    let selected = Event::Selection {
        text: Some(word.text.clone()),
        range: true,
    };
    let painted = Event::Drawn {
        part: "highlight".into(),
        field: None,
        text: None,
        on: None,
        rect: None,
        whole: true,
        covered: false,
        cells: vec![Cells(row, first, last)],
    };
    session.push(host, 10);
    session.hand_over();
    session.push(touch(TouchPhase::Began, first), 1000);
    session.push(touch(TouchPhase::Ended, last), 1400);
    session.push(selected, 1410);
    session.push(painted, 1420);
    session.due(9000);
    (session.standing(), format!("{:?}", session.progress()))
}

/// Drags over every word of `block`, which `print` puts on a pane.
fn judge(block: &str, columns: u16, print: impl FnOnce(&mut Pane)) {
    let mut pane = Pane::new("h1/p1", columns, 30, &Greeting::default());
    print(&mut pane);
    let place = pane.moved_block();
    let (row, column, columns) = place.unwrap_or_else(|| panic!("no block {block:?}"));
    let spot = Spot {
        pane: "p1".into(),
        row,
        column,
        columns,
        text: pane.block_text(),
    };
    // The prompt follows the block.
    let end = pane.screen.cursor().map_or(row, |cursor| cursor.y);
    let words = words(&pane, row, end);
    let all: String = words.iter().map(|word| word.text.as_str()).collect();
    let wanted: String = block.chars().filter(|c| !c.is_whitespace()).collect();
    assert_eq!(all, wanted, "every word is dragged over");
    for word in words {
        let (standing, why) = drag(block, &spot, &word);
        let word = word.text;
        assert_eq!(standing, Standing::Settled, "{word:?} at {columns}: {why}");
    }
}

#[test]
fn every_word_of_a_block_is_where_the_judge_expects_it() {
    for columns in WIDTHS {
        for name in NAMES {
            let block = print::block(name).unwrap_or_default();
            judge(&block, columns, |pane| {
                pane.run_from_host(&format!("block {name}"));
            });
        }
    }
}

/// A gesture may print a text of its own. The characters whose width terminals
/// do not agree on are counted as this one counts them.
#[test]
fn a_printed_text_is_where_the_judge_expects_it() {
    for text in [
        "a 👍🏽 b ❤\u{fe0f} c ☀ d",
        "家族 👨\u{200d}👩\u{200d}👧\u{200d}👦 です 👩🏽\u{200d}🚀 x",
        "旗 🇯🇵 🇫🇷🇯🇵 x",
        "e\u{301} か\u{3099} ﾊﾟ ｶ x ① … — x",
        "一行目 あ\n  二行目は字下げ 🍣 x",
    ] {
        for columns in WIDTHS {
            judge(text, columns, |pane| {
                pane.print(text);
            });
        }
    }
}
