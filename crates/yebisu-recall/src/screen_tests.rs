use super::{patch::plain_state, *};
use crate::{model::PaintReason, tap::noise::Noise};
use alacritty_terminal::grid::{Cursor, Dimensions, Grid};

/// Every cell and cursor in full, and what `Tap` mirrors.
#[derive(Debug, PartialEq)]
struct State {
    primary: Vec<String>,
    alternate: Option<Vec<String>>,
    mirrored: String,
    mode: TermMode,
    style: String,
    colors: Vec<String>,
    unfinished: Vec<u8>,
}

fn cell(cell: &Cell) -> String {
    format!(
        "{:?} {:?} {:?} {:?} {:?} {:?} {:?}",
        cell.c,
        cell.fg,
        cell.bg,
        cell.flags,
        cell.zerowidth().unwrap_or(&[]),
        cell.underline_color(),
        cell.hyperlink().map(|link| link.uri().to_owned()),
    )
}

fn cursor(name: &str, cursor: &Cursor<Cell>) -> String {
    format!(
        "{name} {:?} {} {} {:?}",
        cursor.point,
        cursor.input_needs_wrap,
        cell(&cursor.template),
        cursor.charsets
    )
}

fn grid(grid: &Grid<Cell>) -> Vec<String> {
    let mut state = vec![
        cursor("cursor", &grid.cursor),
        cursor("saved", &grid.saved_cursor),
    ];
    for line in -(grid.history_size() as i32)..grid.screen_lines() as i32 {
        let cells = grid[Line(line)][..].iter().map(cell).collect::<Vec<_>>();
        state.push(format!("{line}: {}", cells.join("|")));
    }
    state
}

fn state(screen: &mut Screen) -> State {
    let tap = &mut screen.tap;
    let alternate = tap.alternate().then(|| grid(tap.grid()));
    let mut primary = tap.with_primary(grid);
    let shadow = tap.shadow();
    if alternate.is_none() {
        primary.push(cursor("hidden", &shadow.alt_saved));
    }
    State {
        primary,
        alternate,
        mirrored: format!("{:?}", plain_state(shadow)),
        mode: *tap.term().mode(),
        style: format!("{:?}", tap.term().cursor_style()),
        colors: (0..269)
            .map(|index| format!("{:?}", tap.term().colors()[index]))
            .collect(),
        unfinished: tap.unfinished(),
    }
}

fn restored(screen: &mut Screen) -> Screen {
    let bytes = screen.keyframe();
    let mut copy = Screen::new(screen.cols(), screen.rows());
    copy.apply(&Event::Paint {
        reason: PaintReason::Keyframe,
        bytes,
    });
    copy
}

fn assert_same(a: &mut Screen, b: &mut Screen, when: &str) {
    let (a, b) = (state(a), state(b));
    if a == b {
        return;
    }
    for (a, b) in a.primary.iter().zip(&b.primary) {
        assert_eq!(a, b, "primary {when}");
    }
    if let (Some(a), Some(b)) = (&a.alternate, &b.alternate) {
        for (a, b) in a.iter().zip(b) {
            assert_eq!(a, b, "alternate {when}");
        }
    }
    assert_eq!(a, b, "{when}");
}

/// Plays random output with a keyframe in the middle, and compares every
/// frame after it with a screen that never had one.
fn survives(seed: u64) {
    let mut noise = Noise(seed);
    let mut cols = 1 + noise.below(40);
    let mut rows = 1 + noise.below(12);
    let mut screen = Screen::new(cols as u16, rows as u16);
    let play = |screen: &mut Screen, event: &Event| screen.apply(event);
    for _ in 0..1 + noise.below(4) {
        let count = noise.below(60);
        let bytes = noise.stream(cols, rows, count);
        play(&mut screen, &Event::Output(bytes));
        if noise.chance(30) {
            (cols, rows) = (1 + noise.below(40), 1 + noise.below(12));
            let (cols, rows) = (cols as u16, rows as u16);
            play(&mut screen, &Event::Size { cols, rows });
        }
        if noise.chance(20) {
            screen.end_sync();
        }
    }
    let mut copy = restored(&mut screen);
    assert_same(&mut screen, &mut copy, &format!("restored, seed {seed}"));
    for step in 0..6 {
        let bytes = noise.stream(cols, rows, 12);
        let events = if noise.chance(20) {
            (cols, rows) = (1 + noise.below(40), 1 + noise.below(12));
            let (cols, rows) = (cols as u16, rows as u16);
            vec![Event::Output(bytes), Event::Size { cols, rows }]
        } else {
            vec![Event::Output(bytes)]
        };
        for event in &events {
            play(&mut screen, event);
            play(&mut copy, event);
        }
        let when = format!("step {step}, seed {seed}");
        assert_eq!(screen.frame(), copy.frame(), "{when}");
        assert_same(&mut screen, &mut copy, &when);
    }
}

/// `YEBISU_SEEDS=from+count` plays others, for a long run.
#[test]
fn a_keyframe_anywhere_changes_nothing_after_it() {
    let range = std::env::var("YEBISU_SEEDS").unwrap_or_default();
    let (from, count) = range.split_once('+').unwrap_or(("0", "200"));
    let number = |text: &str| text.parse::<u64>().unwrap_or(0);
    (number(from)..number(from) + number(count)).for_each(survives);
}

/// 400,000 cells, each in colours of its own, are more than an entry holds.
#[test]
fn a_keyframe_always_fits_an_entry() {
    let (cols, rows) = (1000, 400);
    let mut screen = Screen::with_history(cols, rows, 0);
    let mut noise = Noise(1);
    let mut bytes = Vec::new();
    for _ in 0..usize::from(cols) * usize::from(rows) - 1 {
        let [r, g, b, x, y, z, ..] = noise.next().to_le_bytes();
        let letter = char::from(b'a' + r % 26);
        bytes.extend(format!("\x1b[38;2;{r};{g};{b};48;2;{x};{y};{z}m{letter}").bytes());
    }
    screen.apply(&Event::Output(bytes));
    let bytes = screen.keyframe();
    assert!(bytes.len() < crate::model::MAX_PAYLOAD);
    let mut copy = Screen::with_history(cols, rows, 0);
    let reason = PaintReason::Keyframe;
    copy.apply(&Event::Paint { reason, bytes });
    assert_eq!(copy.text(), screen.text());
}

/// A file can hold any keyframe. Whatever it says, nothing breaks.
#[test]
fn a_keyframe_from_a_stranger() {
    let patches = [
        r#"{"drawn":3,"shown":{"cursor":{"line":-7,"column":99999,"wraps":true,"pen":{"t":"","f":7,"b":9999999,"s":65535},"lines":[true,true,true,true]}}}"#,
        r#"{"drawn":0,"shown":{"rows":[[0,[[18446744073709551615,{"t":"x","f":0,"b":0,"s":0}],[2,{"t":"x","f":0,"b":0,"s":0}]]]]}}"#,
        r#"{"drawn":0,"shown":{"rows":[[0,[[10,{"t":"日","f":0,"b":0,"s":0}]]],[-5,[]],[99,[]]]}}"#,
        r#"{"drawn":0,"shown":{"rows":[[1,[[10,{"t":"日","f":0,"b":0,"s":65535}]]]]}}"#,
        r#"{"drawn":0,"hidden":{"rows":[[1,[[10,{"t":"\u001b","f":0,"b":0,"s":1}]]]]},"shown":{}}"#,
        r#"{"drawn":99999999999,"shown":{}}"#,
        r#"{"drawn":0,"preceding":"\u0301","shown":{},"titles":{"now":null,"saved":[null,"a"]}}"#,
        "not json",
    ];
    for patch in patches {
        for hidden in ["", "\x1b[?1049h"] {
            let mut screen = Screen::new(10, 3);
            let bytes = format!("\x1b_yebisu-keyframe;{patch}\x1b\\abc{hidden}def");
            screen.apply(&Event::Paint {
                reason: PaintReason::Keyframe,
                bytes: bytes.into_bytes(),
            });
            let output = Noise(patch.len() as u64).stream(10, 3, 300);
            screen.apply(&Event::Output(output));
            screen.apply(&Event::Size { cols: 4, rows: 9 });
            assert_eq!(screen.frame().cells.len(), 36);
            restored(&mut screen);
        }
    }
}

#[test]
fn a_program_cannot_forge_a_patch() {
    let forged =
        "\x1b_yebisu-keyframe;{\"drawn\":0,\"titles\":{\"now\":\"x\",\"saved\":[]}}\x1b\\ok";
    let mut screen = Screen::new(10, 3);
    screen.apply(&Event::Output(forged.as_bytes().to_vec()));
    screen.apply(&Event::Paint {
        reason: PaintReason::Attached,
        bytes: forged.as_bytes().to_vec(),
    });
    assert_eq!((screen.title(), screen.text()[0].as_str()), (None, "ok"));
}

#[test]
fn a_frame_shows_what_was_written() {
    let mut screen = Screen::new(6, 2);
    let bytes = "\x1b[1;31ma\x1b[0;4:3;48;2;1;2;3m日\x1b[me\u{301}\x1b]4;1;#010203\x07\x1b[6 q";
    screen.apply(&Event::Output(bytes.as_bytes().to_vec()));
    let frame = screen.frame();
    let row = frame.row(0);
    let texts: Vec<String> = row.iter().map(|cell| cell.text.to_string()).collect();
    assert_eq!(texts, ["a", "日", " ", "e\u{301}", " ", " "]);
    let widths: Vec<u8> = row.iter().map(|cell| cell.width).collect();
    assert_eq!(widths, [1, 2, 0, 1, 1, 1]);
    assert!(row[0].flags.contains(Style::BOLD));
    assert_eq!(row[0].fg, Color::Rgb([1, 2, 3]), "red was redefined");
    assert!(row[1].flags.contains(Style::CURLY_UNDERLINE));
    assert_eq!(row[1].bg, Color::Rgb([1, 2, 3]));
    assert_eq!((row[3].fg, row[3].bg), (Color::Default, Color::Default));
    let cursor = CursorView {
        col: 4,
        row: 0,
        shape: CursorShape::Bar,
        blinking: false,
        visible: true,
    };
    assert_eq!(frame.cursor, cursor);
    assert_eq!(frame.row(7), []);
    assert_eq!(screen.text(), ["a日e\u{301}", ""]);
    assert_eq!(screen.text_at(0, 1, 2), "日");
    assert_eq!(screen.text_at(9, 1, 2), "");
}
