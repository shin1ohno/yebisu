use super::{keyframe::write_within, *};
use crate::{
    model::PaintReason,
    tap::{
        noise::{Noise, seeds},
        state,
    },
};
use alacritty_terminal::vte::ansi::Rgb;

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
    state::assert_same(&mut a.tap, &mut b.tap, when);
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

#[test]
fn a_keyframe_anywhere_changes_nothing_after_it() {
    seeds(200).for_each(survives);
}

/// Fills a screen with cells of which each has colours of its own, some of them
/// wide. Printing a million of them takes a test half a minute.
fn colourful(cols: u16, rows: u16) -> Screen {
    let mut screen = Screen::with_history(cols, rows, 0);
    screen.apply(&Event::Output(b"shell\x1b[?1049h\x1b[3;4H".to_vec()));
    let mut noise = Noise(1);
    for line in 0..i32::from(rows) {
        let row = &mut screen.tap.grid_mut()[Line(line)];
        for column in (0..usize::from(cols) - 1).step_by(2) {
            let [r, g, b, x, y, z, letter, wide] = noise.next().to_le_bytes();
            let (fg, bg) = (Rgb { r, g, b }, Rgb { r: x, g: y, b: z });
            let cell = |c: char, flags: Flags| Cell {
                c,
                fg: PenColor::Spec(fg),
                bg: PenColor::Spec(bg),
                flags,
                extra: None,
            };
            let letter = char::from(b'a' + letter % 26);
            let (first, second) = if wide % 4 == 0 {
                (
                    cell('日', Flags::WIDE_CHAR),
                    cell(' ', Flags::WIDE_CHAR_SPACER),
                )
            } else {
                (cell(letter, Flags::empty()), cell('x', Flags::BOLD))
            };
            row[Column(column)] = first;
            row[Column(column + 1)] = second;
        }
    }
    screen
}

const HEADER: &[u8] = b"\x1b_yebisu-keyframe;";

#[test]
fn a_keyframe_always_fits_an_entry() {
    let mut screen = colourful(1000, 1000);
    let bytes = screen.keyframe();
    assert!(bytes.len() < 16 << 20, "{} bytes", bytes.len());
    assert!(!bytes.starts_with(HEADER), "it should not have fitted");
    let mut copy = Screen::with_history(1000, 1000, 0);
    let reason = PaintReason::Keyframe;
    copy.apply(&Event::Paint { reason, bytes });
    assert_eq!(copy.text(), screen.text());
    assert_eq!(copy.frame().cursor, screen.frame().cursor);
    assert!(copy.alternate());
    copy.apply(&Event::Output(b"\x1b[?1049l".to_vec()));
    assert_eq!(copy.text()[0], "shell");
}

/// The limit holds for the drawing, for the patch and for the output that has
/// not ended; just above what everything takes, everything is kept.
#[test]
fn a_keyframe_keeps_to_its_limit() {
    let mut screen = colourful(40, 10);
    // Halves of wide characters: a patch for every row.
    let halves = "\x1b[1;1H日\x08\x1b[P".repeat(3) + "\x1b[?2026hwaits";
    screen.apply(&Event::Output(halves.into_bytes()));
    let whole = screen.keyframe();
    assert!(whole.starts_with(HEADER));
    for limit in (0..whole.len()).step_by(97) {
        let bytes = write_within(&mut screen.tap, limit);
        assert!(!bytes.starts_with(HEADER), "{limit} of {}", whole.len());
        let mut copy = Screen::with_history(40, 10, 0);
        let reason = PaintReason::Keyframe;
        copy.apply(&Event::Paint { reason, bytes });
        assert_eq!(copy.text(), screen.text());
        assert!(copy.sync_pending());
    }
    assert_eq!(write_within(&mut screen.tap, whole.len()), whole);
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
        r#"{"drawn":0,"shown":{"rows":[[0,[[10,{"t":"x","f":0,"b":0,"s":0,"l":"http://a"}]]]]}}"#,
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

/// Deleting characters moves the mark of a wrapped row away from the edge,
/// where a viewer would join two rows by it.
#[test]
fn only_the_last_cell_says_that_a_row_goes_on() {
    let mut screen = Screen::new(5, 3);
    screen.apply(&Event::Output(b"abcdefg".to_vec()));
    let wraps = |screen: &Screen| -> Vec<usize> {
        let cells = screen.frame().cells;
        let marked = |cell: &CellView| cell.flags.contains(Style::WRAPS);
        (0..cells.len()).filter(|at| marked(&cells[*at])).collect()
    };
    assert_eq!(wraps(&screen), [4]);
    screen.apply(&Event::Output(b"\x1b[1;1H\x1b[2P".to_vec()));
    assert_eq!((screen.text()[0].as_str(), wraps(&screen)), ("cde", vec![]));
}

/// 2 KB for each cell, which nobody ever saw.
#[test]
fn the_address_of_a_link_is_not_kept() {
    let mut screen = Screen::new(10, 3);
    let link = format!(
        "\x1b]8;;http://{}\x1b\\link\x1b]8;;\x1b\\",
        "a".repeat(1900)
    );
    screen.apply(&Event::Output(link.into_bytes()));
    assert_eq!(screen.text()[0], "link");
    let cells = &screen.tap.grid()[Line(0)][..];
    assert!(cells.iter().all(|cell| cell.extra.is_none()));
    assert!(screen.keyframe().len() < 500);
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
