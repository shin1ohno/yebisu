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

/// How a terminal in line mode echoes a key that is no text.
pub(super) fn caret(chord: &str) -> &'static str {
    match chord {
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
    }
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

/// Addresses of each kind, one of them longer than a row.
pub(super) fn links(cols: u16) -> String {
    let fill = "0123456789".repeat(usize::from(cols) / 10 + 1);
    format!(
        "見て https://example.com/plain?q=1. この文は続きます\n\
         \x1b]8;;https://example.com/osc8\x1b\\OSC 8 のリンク\x1b]8;;\x1b\\\n\
         https://example.com/wrapped/{fill}/end\n"
    )
}
