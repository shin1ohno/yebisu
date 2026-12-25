//! Readings, and the way back from them.

use super::*;

fn readings(line: &str) -> Vec<Reading> {
    let mut all = Vec::new();
    each(line, |reading| all.push(reading));
    all
}

/// What the characters of `part` were made of.
fn source<'a>(line: &'a str, reading: &Reading, part: &str) -> Vec<&'a str> {
    let at = reading.text.find(part);
    let at = at.unwrap_or_else(|| panic!("{part:?} is not in {:?}", reading.text));
    let places = reading.places(&(at..at + part.len()), 0);
    places.into_iter().map(|place| &line[place]).collect()
}

#[test]
fn escapes_are_read_and_found_again() {
    let line = "133;C;cmdline_url=export%20DB_PASSWORD%3Dhun%74er2 100% \\u003d\\x41 日本%E3%81%82";
    let all = readings(line);
    assert_eq!(all.len(), 1);
    assert_eq!(
        all[0].text,
        "133;C;cmdline_url=export DB_PASSWORD=hunter2 100% =A 日本あ"
    );
    assert_eq!(source(line, &all[0], "hunter2"), ["hun%74er2"]);
    assert_eq!(source(line, &all[0], "=A"), ["\\u003d\\x41"]);
    assert_eq!(source(line, &all[0], "あ"), ["%E3%81%82"]);
    // Bytes that are no text keep their places.
    let line = "a%FFb%41";
    assert_eq!(readings(line)[0].text, "a?bA");
    assert_eq!(source(line, &readings(line)[0], "A"), ["%41"]);
    for line in ["100%", "50% done", "%zz", "a\\", "%", "%4", "\\u12", "日%"] {
        assert_eq!(readings(line), [], "{line}");
    }
}

#[test]
fn letters_of_the_other_width_are_read_as_usual() {
    let line = "ﾊﾟｽﾜｰﾄﾞ: ｈｕｎｔｅｒ２";
    let all = readings(line);
    assert_eq!(all[0].text, "パスワード: hunter2");
    assert_eq!(source(line, &all[0], "ド: h"), ["ﾄﾞ: ｈ"]);
    let line = "ハ\u{309a}スワート\u{3099}：x";
    assert_eq!(readings(line)[0].text, "パスワード:x");
    assert_eq!(readings("パスワード 日本語 é"), []);
    // A mark with nothing before it.
    assert_eq!(readings("\u{3099}a")[0].text, "\u{3099}a");
}

#[test]
fn base64_and_digits_of_a_text_are_read() {
    let line = "99;e=1;cGFzc3dvcmQ6IGh1bnRlcjJodW50ZXIy ok";
    let all = readings(line);
    assert_eq!(all[0].text, "password: hunter2hunter2");
    assert_eq!(
        source(line, &all[0], "hunter2hunter2"),
        ["Gh1bnRlcjJodW50ZXIy"]
    );
    let line = "+q70617373776f7264";
    assert_eq!(readings(line)[0].text, "password");
    assert_eq!(source(line, &readings(line)[0], "word"), ["776f7264"]);
    for line in [
        "a_very_long_name_of_a_function",
        "9f86d081884c7d659a2feaa0c55ad015a3bf4f1b2b0b822cd15d6c15b0f00a08",
        "/home/user/yebisu/crates/yebisu-recorder/src",
        "q7Zt3Lw9Xk2Vb8Nm4Rf6Hj1Yc5Pd0SgUaTeQiWoEx8",
    ] {
        assert_eq!(readings(line), [], "{line}");
    }
}

fn page(rows: &[&str]) -> Page {
    let mut page = Page::default();
    for (at, row) in rows.iter().enumerate() {
        page.push_text(row, at as u64 * 1_000);
    }
    page
}

#[test]
fn rows_of_a_dump_are_one_text() {
    let xxd = [
        "$ xxd x",
        "00000000: 7061 7373 776f 7264 3a20 6875 6e74 6572  password: hunter",
        "00000010: 3268 756e 7465 7232 0a                   2hunter2.",
        "$",
    ];
    let hexdump = [
        "00000000  70 61 73 73 77 6f 72 64  3a 20 68 75 6e 74 65 72  |password: hunter|",
        "00000010  32 68 75 6e 74 65 72 32  0a                       |2hunter2.|",
        "00000019",
    ];
    for rows in [&xxd[..], &hexdump[..]] {
        let page = page(rows);
        let dumps = dumps(&page);
        assert_eq!(dumps.len(), 1, "{rows:?}");
        assert_eq!(dumps[0].text.trim_end(), "password: hunter2hunter2");
        let places = dumps[0].places(&(10..24), 0);
        let shown: String = places
            .iter()
            .map(|place| &page.text[place.clone()])
            .collect();
        let shown = shown.replace(' ', "");
        assert_eq!(shown, "68756e7465723268756e74657232hunter2hunter2");
    }
    for row in [
        "2026122512 11 22 33 words",
        "12345678 commits",
        "0a1b2c3d  fix the build",
        "",
        "deadbeef",
    ] {
        assert!(dumps(&page(&[row])).is_empty(), "{row}");
    }
}
