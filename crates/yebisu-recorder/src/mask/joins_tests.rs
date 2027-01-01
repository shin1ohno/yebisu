//! Values at the start of a row below one whose line was broken there once. The
//! terminal still says that the two are one line. All secrets are made up.

use super::{
    layouts::RANDOM,
    scenarios::{GH, List, PEM, pem},
};

const COLS: u16 = 60;
/// Rows of every screen here.
const ROWS: u16 = 24;
const PASSWORD: &str = "hunter2hunter2";

/// `length` columns of words; the last one ends in the last column.
fn words(length: usize) -> String {
    let mut text = "compiling the next crate and checking all of it ".repeat(length / 40 + 1);
    text.truncate(length - 1);
    text + "s"
}

/// Ways to the start of an empty row with a broken line above it.
fn ways() -> Vec<(&'static str, String)> {
    let long = format!("{} and the rest of the line", words(usize::from(COLS)));
    let below = "\r\n".repeat(usize::from(ROWS) - 1);
    vec![
        ("a status line is erased", format!("{long}\r\x1b[K")),
        (
            "a line went half off the screen before clear",
            format!("{long}{below}\x1b[H\x1b[2J\x1b[3J"),
        ),
        (
            "a full screen is drawn anew",
            format!("\x1b[?1049h\x1b[H{long}\x1b[2;1H\x1b[2K"),
        ),
        (
            "a row comes between the two",
            format!("\x1b[3;1H{long}\x1b[4;1H\x1b[L"),
        ),
        (
            "the lower row goes away",
            format!("\x1b[3;1H{long}\x1b[4;1H\x1b[M"),
        ),
        (
            "everything below goes away",
            format!("\x1b[3;1H{long}\x1b[4;1H\x1b[J"),
        ),
    ]
}

pub(super) fn add(list: &mut List) {
    let id = format!("{}{}", "AKIA", "Z7Q3R9T5V2X4B6N8");
    for (way, before) in ways() {
        for (what, text, value) in [
            ("a key's id", id.clone(), id.as_str()),
            ("a token", GH.to_owned(), GH),
            (
                "a command",
                format!("mysql -u root -p{PASSWORD} shop"),
                PASSWORD,
            ),
            ("a label", format!("secret: {PASSWORD}"), PASSWORD),
            (
                "an option",
                format!("--password {PASSWORD} --dry"),
                PASSWORD,
            ),
        ] {
            let name = format!("{what} where {way}");
            let writes = vec![before.clone().into(), format!("{text}\r\n$ ").into()];
            list.typed(&name, COLS, writes, &[value]).rows(ROWS);
        }
        // Letters and digits that nothing names say what they are when all are there.
        let name = format!("a random value where {way}");
        list.typed(
            &name,
            COLS,
            vec![before.clone().into(), format!("{RANDOM}\r\n$ ").into()],
            &[RANDOM],
        )
        .rows(ROWS)
        .at_once();
        let name = format!("a private key where {way}");
        let writes = vec![before.clone().into(), format!("{}$ ", pem()).into()];
        list.typed(&name, COLS, writes, &PEM).rows(ROWS).at_once();
        for (what, value) in [("a key's id", id.as_str()), ("a token", GH)] {
            let mut writes = vec![before.clone().into_bytes()];
            writes.extend(value.chars().map(|c| c.to_string().into_bytes()));
            writes.push(b"\r\n$ ".to_vec());
            let name = format!("{what} letter by letter where {way}");
            list.typed(&name, COLS, writes, &[value]).rows(ROWS);
        }
    }
    drawn_again(list);
    long_output(list, &id);
}

/// The same two rows, but the lower one is the rest of the line, drawn again.
fn drawn_again(list: &mut List) {
    let label = format!("{} password=", words(usize::from(COLS) - 14));
    let (upper, lower) = PASSWORD.split_at(4);
    for (how, back) in [("erased", "\r\x1b[K"), ("drawn over", "\r")] {
        list.typed(
            &format!("the second row of a value {how}"),
            COLS,
            vec![
                format!("{label}{upper}?r2hunter2").into(),
                format!("{back}{lower}\r\n$ ").into(),
            ],
            &[PASSWORD],
        )
        .rows(ROWS)
        .at_once();
    }
}

/// Lines that are judged without the detour over the screen, below such a row.
fn long_output(list: &mut List, id: &str) {
    let long = format!("{} and the rest of the line", words(usize::from(COLS)));
    let lines = "a line of a long build log, and nothing else\r\n".repeat(400);
    list.typed(
        "long output below a broken line",
        COLS,
        vec![
            format!("{long}\r\x1b[K\x1b[A").into(),
            format!("\r\n{id}\r\n{lines}").into(),
        ],
        &[id],
    )
    .rows(ROWS);
}
