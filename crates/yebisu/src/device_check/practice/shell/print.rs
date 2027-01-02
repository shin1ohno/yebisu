//! What the shell's commands print.
use std::{iter::Peekable, str::Chars};

/// The words of a command line; quotes group and are taken off.
pub(super) fn words(line: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote = None;
    for c in line.chars() {
        match quote {
            Some(open) if c == open => quote = None,
            Some(_) => word.get_or_insert_default().push(c),
            None if matches!(c, '\'' | '"') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            None if c.is_whitespace() => words.extend(word.take()),
            None => word.get_or_insert_default().push(c),
        }
    }
    words.extend(word);
    words
}

/// Up to `digits` digits of a number, or `None` without one.
fn number(rest: &mut Peekable<Chars<'_>>, radix: u32, digits: usize) -> Option<u32> {
    let mut value = None;
    for _ in 0..digits {
        let Some(digit) = rest.peek().and_then(|c| c.to_digit(radix)) else {
            break;
        };
        value = Some(value.unwrap_or(0) * radix + digit);
        rest.next();
    }
    value
}

/// `printf`: the escapes a shell knows, `%s`, `%d` and `%%`. `\xNN` is one
/// byte; bytes that are no UTF-8 show as a terminal shows them.
pub(super) fn printf(format: &str, values: &[String]) -> String {
    let mut out: Vec<u8> = Vec::new();
    let mut values = values.iter();
    let mut rest = format.chars().peekable();
    while let Some(c) = rest.next() {
        let c = match c {
            '%' => match rest.next() {
                Some('s' | 'd') => {
                    out.extend(values.next().map_or("", String::as_str).bytes());
                    continue;
                }
                Some('%') | None => '%',
                Some(other) => {
                    out.push(b'%');
                    other
                }
            },
            '\\' => match rest.next() {
                Some('n') => '\n',
                Some('r') => '\r',
                Some('t') => '\t',
                Some('a') => '\u{7}',
                Some('e') => '\u{1b}',
                Some(digit @ ('0' | 'x')) => {
                    let value = if digit == '0' {
                        Some(number(&mut rest, 8, 3).unwrap_or(0))
                    } else {
                        number(&mut rest, 16, 2)
                    };
                    out.extend(value.and_then(|value| u8::try_from(value).ok()));
                    continue;
                }
                Some(size @ ('u' | 'U')) => {
                    let value = number(&mut rest, 16, if size == 'u' { 4 } else { 8 });
                    match value.and_then(char::from_u32) {
                        Some(c) => c,
                        None => continue,
                    }
                }
                Some('\\') | None => '\\',
                Some(other) => {
                    out.push(b'\\');
                    other
                }
            },
            c => c,
        };
        out.extend(c.encode_utf8(&mut [0; 4]).bytes());
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// How a terminal in line mode echoes a key that is no text. Option is an Escape
/// before the key, or the modifier in an arrow's own sequence.
pub(super) fn caret(chord: &str) -> String {
    if let Some(key) = chord.strip_prefix("alt-") {
        return match key {
            "up" => "^[[1;3A".to_owned(),
            "down" => "^[[1;3B".to_owned(),
            "right" => "^[[1;3C".to_owned(),
            "left" => "^[[1;3D".to_owned(),
            "backspace" => "^[^?".to_owned(),
            "enter" => "^[^M".to_owned(),
            key if key.chars().count() == 1 => format!("^[{key}"),
            key => format!("^[{}", caret(key)),
        };
    }
    let echo = match chord {
        "up" => "^[[A",
        "down" => "^[[B",
        "right" => "^[[C",
        "left" => "^[[D",
        "home" => "^[[H",
        "end" => "^[[F",
        "delete" => "^[[3~",
        "pageup" => "^[[5~",
        "pagedown" => "^[[6~",
        "escape" => "^[",
        "tab" => "    ",
        _ => "^?",
    };
    echo.to_owned()
}

/// Text that shows whether every font and width is right.
pub(super) fn glyphs() -> String {
    let mut out = String::from(
        "日本語 漢字 かな カナ ｶﾅ 한국어 中文\n\
         ┌────────┬────────┐\n\
         │ 罫線   │ ABC123 │\n\
         ├────────┼────────┤\n\
         │ 日本語 │ ▀▄█░▒▓ │\n\
         └────────┴────────┘\n",
    );
    for base in [40, 100] {
        for color in 0..8 {
            out.push_str(&format!("\x1b[{}m    ", base + color));
        }
        out.push_str("\x1b[0m\n");
    }
    for step in 0..32 {
        let (red, blue) = (step * 8, 255 - step * 8);
        out.push_str(&format!("\x1b[48;2;{red};96;{blue}m "));
    }
    out.push_str("\x1b[0m\n");
    out.push_str(
        "\x1b[1m太字 bold\x1b[0m \x1b[3m斜体 italic\x1b[0m \x1b[4m下線 underline\x1b[0m \
         \x1b[7m反転 reverse\x1b[0m \x1b[9m取消 strike\x1b[0m\n",
    );
    out.push_str("Nerd Font: \u{f120} \u{e0b0} \u{f013}\n");
    out.push_str("結合文字: e\u{301} a\u{308} か\u{3099} は\u{309a}\n");
    out.push_str("絵文字: 😀 👩\u{200d}💻 👨\u{200d}👩\u{200d}👧\u{200d}👦 👍🏽 🇯🇵\n");
    out
}

/// The addresses `links` prints, by kind. All are the session's own pages
/// (`pages`), but `mailto:`, which names nobody.
pub(crate) fn link(kind: &str) -> Option<String> {
    let page = |path: &str| format!("{}{path}", super::super::pages::BASE);
    Some(match kind {
        // keep-sorted start
        "kana" => page("/かな/練習"),
        "long" => page(&format!("/long/{}/end", "0123456789".repeat(30))),
        "mailto" => "mailto:practice@practice.invalid".to_owned(),
        "osc8" => page("/osc8"),
        "plain" => page("/plain?q=1"),
        "wide" => page("/wide"),
        // keep-sorted end
        _ => return None,
    })
}

/// The page whose address has this many characters, for one that wraps on the iPad
/// at hand, or is longer than the card shows at once.
pub(crate) fn long_of(length: usize) -> Option<String> {
    let (start, end) = (format!("{}/long/", super::super::pages::BASE), "/end");
    let digits = length.checked_sub(start.len() + end.len())?;
    (1..=LONGEST_LINK).contains(&digits).then(|| {
        let digits: String = "0123456789".chars().cycle().take(digits).collect();
        format!("{start}{digits}{end}")
    })
}

/// A browser takes longer ones, and no plan asks for them.
pub(crate) const LONGEST_LINK: usize = 1600;

/// What an OSC 8 link of `links` shows instead of its address.
pub(crate) const LABEL: &str = "practice page";

/// A line with the link of `kind`, or one of each. The plain one stands in a
/// sentence, so its end has to be found; the long one is longer than any row
/// of an iPad.
pub(super) fn links(kind: Option<&str>) -> Option<String> {
    let Some(kind) = kind else {
        let kinds = ["plain", "osc8", "wide", "mailto", "long"];
        return kinds.into_iter().map(|kind| links(Some(kind))).collect();
    };
    let address = link(kind)?;
    Some(match kind {
        "osc8" => format!("\x1b]8;;{address}\x1b\\{LABEL}\x1b]8;;\x1b\\\n"),
        "kana" => format!("見て {address} この文は続きます\n"),
        "plain" => format!("見て {address}. この文は続きます\n"),
        "wide" => format!("日本語の文の中の {address} を見る\n"),
        _ => format!("{address}\n"),
    })
}

/// How often every third numbered line holds the plain address.
#[derive(Clone, Copy, Default)]
pub(super) struct Linked {
    /// With two, the second begins in the middle of the pane, where the card of the
    /// first does not cover it.
    pub(super) links: u8,
    pub(super) cols: u16,
}

/// Numbered lines, some with an address.
pub(super) fn numbered(count: u32, linked: Linked) -> String {
    let address = link("plain")
        .filter(|_| linked.links > 0)
        .unwrap_or_default();
    let mut line = format!(" {address}");
    if linked.links > 1 {
        // Behind the number, which takes five columns.
        let gap = usize::from(linked.cols / 2)
            .saturating_sub(5 + line.len())
            .max(1);
        line.push_str(&format!("{}{address}", " ".repeat(gap)));
    }
    (1..=count)
        .map(|number| {
            if linked.links > 0 && number % 3 == 0 {
                format!("{number:05}{line}\n")
            } else {
                format!("{number:05} 番号の行\n")
            }
        })
        .collect()
}

/// A text to be selected, by its name. The judge lays the same text out by
/// itself (`selects`), so nothing in it depends on the pane.
pub(crate) fn block(name: &str) -> Option<String> {
    // Longer than two rows of the widest iPad and without a blank in it.
    let path = || format!("/practice/{}end.txt", "long-folder-name/".repeat(21));
    let wide = || "折り返しを確かめる全角の長い行です。".repeat(9);
    let emoji = "会議 😀 と 👩\u{200d}💻 と 🇯🇵 の行です";
    Some(match name {
        // keep-sorted start
        // One of the two Japanese lines leaves the last column of a row blank on
        // every width, because they begin one column apart.
        "all" => format!("{}\n{emoji}\n{}\na{}\n短い行\n", path(), wide(), wide()),
        "emoji" => format!("{emoji}\n"),
        "mixed" => format!("{}\n{emoji}\n短い行\n", path()),
        "numbers" => (1..=5)
            .map(|n| format!("{n:05} line {n} of five\n"))
            .collect(),
        "path" => format!("{}\n", path()),
        "wide" => "日本語 ABC かな カナ 漢字\n全角の文字が続く行です\n".to_owned(),
        // keep-sorted end
        _ => return None,
    })
}

/// Rows left free above a block: the edit bar lies over the top 48 pt of the
/// terminal, and the smallest font has rows of about 10 pt.
pub(crate) const ROOM: u16 = 5;
