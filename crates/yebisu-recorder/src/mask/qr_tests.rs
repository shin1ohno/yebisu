//! QR codes in the ways programs draw them.

use super::*;
use crate::mask::{Masker, scan::Shade, tests::rules};
use yebisu_recall::model::{Event, Moment};

/// Version 2, made with an encoder: `otpauth://totp/x?secret=JBSWY3DP`.
pub(in crate::mask) const CODE: [&str; 25] = [
    "#######..#.##.#.#.#######",
    "#.....#.#..#..##..#.....#",
    "#.###.#.##.#.#..#.#.###.#",
    "#.###.#..#.##.##..#.###.#",
    "#.###.#.#...#.#.#.#.###.#",
    "#.....#..##..#.#..#.....#",
    "#######.#.#.#.#.#.#######",
    "........#..##..##........",
    "#.#.#.#..##.#.##..#..#..#",
    ".##.#..#.#..##..#.##.#.#.",
    "#..##.##..##..#.##..#.##.",
    ".#.#...#.##.#..#..#.##..#",
    "##..#.##.#.##.##.#.#..##.",
    ".##.##.#..#..#.#.##.#..##",
    "#.#..##.##.#.##..#..##.#.",
    ".#.##..#.#..##.#.#.#..#.#",
    "#..#.##.#.##..#.######.#.",
    "........##..#.###...#.##.",
    "#######..#.#..#.#.#.##..#",
    "#.....#.#.##.##.#...#.#..",
    "#.###.#..#..#.#.######.##",
    "#.###.#.#.##..##.#..#.#..",
    "#.###.#.##..#.#..##.##.#.",
    "#.....#..#.##..#.#.#..#.#",
    "#######.#.#..##.##.#.##.#",
];

fn module(x: usize, y: usize, border: usize) -> bool {
    y.checked_sub(border)
        .and_then(|y| CODE.get(y))
        .and_then(|row| row.as_bytes().get(x.checked_sub(border)?))
        == Some(&b'#')
}

/// Two modules in one character.
fn half_blocks(inverted: bool, border: usize) -> String {
    let side = CODE.len() + 2 * border;
    let mut out = String::new();
    for y in (0..side).step_by(2) {
        for x in 0..side {
            let bit = |y| module(x, y, border) != inverted;
            out.push(match (bit(y), y + 1 < side && bit(y + 1)) {
                (true, true) => '█',
                (true, false) => '▀',
                (false, true) => '▄',
                (false, false) => ' ',
            });
        }
        out += "\r\n";
    }
    out
}

/// One module in two characters: `dark` and `bright` with what they need.
fn doubled(dark: &str, bright: &str, end: &str, border: usize) -> String {
    let side = CODE.len() + 2 * border;
    let mut out = String::new();
    for y in 0..side {
        for x in 0..side {
            out += if module(x, y, border) { dark } else { bright };
        }
        out += end;
        out += "\r\n";
    }
    out
}

/// Two modules in one character, both by colour.
fn coloured_halves(border: usize) -> String {
    let side = CODE.len() + 2 * border;
    let mut out = String::new();
    for y in (0..side).step_by(2) {
        for x in 0..side {
            let ink = if module(x, y, border) { 30 } else { 97 };
            let paper = if module(x, y + 1, border) { 40 } else { 107 };
            out += &format!("\x1b[{ink};{paper}m▀");
        }
        out += "\x1b[0m\r\n";
    }
    out
}

fn masked(text: &str, rows: u16) -> String {
    let mut masker = Masker::new(rules(), 100, rows);
    let mut out = Vec::new();
    let mut keep = |_, event| {
        if let Event::Output(bytes) = event {
            out.extend(bytes);
        }
    };
    masker.push(Moment(0), Event::Output(text.as_bytes().to_vec()));
    masker.poll(Moment(2_000), &mut keep);
    masker.finish(&mut keep);
    String::from_utf8(out).unwrap_or_else(|e| panic!("{e}"))
}

#[test]
fn every_drawing_becomes_an_even_area() {
    let drawings = [
        ("half blocks", half_blocks(false, 2)),
        ("inverted", half_blocks(true, 2)),
        ("without a border", half_blocks(false, 0)),
        ("full blocks", doubled("██", "  ", "", 2)),
        (
            "coloured blanks",
            doubled("\x1b[40m  ", "\x1b[47m  ", "\x1b[0m", 2),
        ),
        (
            "coloured by number",
            doubled("\x1b[48;5;16m  ", "\x1b[48;5;231m  ", "\x1b[m", 2),
        ),
        (
            "true colour",
            doubled(
                "\x1b[48;2;0;0;0m  ",
                "\x1b[48;2;255;255;255m  ",
                "\x1b[m",
                2,
            ),
        ),
        ("reversed blanks", doubled("  ", "\x1b[7m  \x1b[27m", "", 2)),
        ("coloured halves", coloured_halves(2)),
        ("signs", doubled("##", "  ", "", 1)),
    ];
    for (name, drawing) in drawings {
        for rows in [60, 16] {
            let out = masked(
                &format!("scan this:\r\n{drawing}then press enter\r\n"),
                rows,
            );
            assert!(
                out.contains("scan this:") && out.contains("then press enter"),
                "{name}: {out}"
            );
            // An even row of the border may stay; it says nothing.
            for line in out.lines().filter(|line| !line.contains('\x1b')) {
                let mut signs = line.chars().filter(|c| "█▀▄# ".contains(*c));
                let first = signs.next();
                let words = line.contains("this") || line.contains("then");
                assert!(
                    words || signs.all(|sign| Some(sign) == first),
                    "{name} at {rows} rows: {line} in\n{out}"
                );
            }
            // Of a row's colours only the last one may stay; a border has one.
            for line in out.lines() {
                let colours: Vec<&str> = line
                    .split('\x1b')
                    .skip(1)
                    .map(|part| part.trim_end_matches([' ', '▒']))
                    .collect();
                let mut kinds = colours.clone();
                kinds.sort_unstable();
                kinds.dedup();
                assert!(colours.len() <= 4 || kinds.len() <= 2, "{name}: {line:?}");
            }
        }
    }
}

#[test]
fn other_drawings_stay() {
    let bars: String = (0..40)
        .map(|n| format!("{}{}\r\n", "█".repeat(n), "░".repeat(40 - n)))
        .collect();
    let logo = " ▐▛███▜▌\r\n▝▜█████▛▘\r\n  ▘▘ ▝▝\r\n".repeat(8);
    let boxes: String = (0..30)
        .map(|n| format!("\x1b[4{}m   \x1b[0m   ", n % 8))
        .collect::<String>()
        + "\r\n";
    for drawing in [bars, logo, boxes.repeat(20)] {
        assert_eq!(masked(&drawing, 60), drawing);
    }
}

#[test]
fn noise_is_no_code() {
    let mut state = 7_u32;
    let mut noise = || {
        state = state.wrapping_mul(1_103_515_245).wrapping_add(12_345);
        [' ', '▀', '▄', '█'][(state >> 16) as usize % 4]
    };
    for _ in 0..30 {
        let mut page = Page::default();
        for row in 0..40 {
            let line: String = (0..80).map(|_| noise()).collect();
            page.push_text(&line, row * 1_000);
        }
        let shade = |_| Shade {
            ink: true,
            paper: false,
        };
        assert_eq!(find(&page, shade), Vec::new());
    }
}
