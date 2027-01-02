//! One form for text that people type in several ways.

/// Half-width Japanese from U+FF61 on, as full-width hiragana.
const HALF_WIDTH: &str = "。「」、・をぁぃぅぇぉゃゅょっーあいうえおかきくけこさしすせそ\
                          たちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわん";
/// Kana whose voiced form is the next code point.
const VOICED: &str = "かきくけこさしすせそたちつてとはひふへほゝ";
/// Kana whose semi-voiced form is the code point after that.
const SEMI_VOICED: &str = "はひふへほ";

/// The first `limit` characters of `text` in one form: lower case, full-width
/// letters as half-width ones, katakana of both widths as hiragana with its
/// voiced marks joined, dashes as `-`, curved quotes as straight ones, and one
/// space for any run of spaces or control characters. Characters that only
/// steer the text direction and the accents of Latin letters are left out.
pub fn fold(text: &str, limit: usize) -> String {
    let mut out = String::new();
    for c in text.chars().take(limit) {
        match narrow(c) {
            c if is_accent(c) => {}
            // Zero-width and direction characters.
            '\u{ad}'
            | '\u{61c}'
            | '\u{200b}'..='\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}'
            | '\u{fe00}'..='\u{fe0f}'
            | '\u{feff}' => {}
            '\u{3099}' | '\u{309b}' | '\u{ff9e}' => join(&mut out, voiced),
            '\u{309a}' | '\u{309c}' | '\u{ff9f}' => join(&mut out, semi_voiced),
            c if c.is_whitespace() || c.is_control() => {
                if !out.is_empty() && !out.ends_with(' ') {
                    out.push(' ');
                }
            }
            // The small form of a dotted capital I holds an accent of its own.
            c => out.extend(c.to_lowercase().filter(|c| !is_accent(*c)).map(plain)),
        }
    }
    if out.ends_with(' ') {
        out.pop();
    }
    out
}

fn is_accent(c: char) -> bool {
    matches!(c, '\u{300}'..='\u{36f}')
}

/// The half-width form of a letter and the hiragana form of a kana.
fn narrow(c: char) -> char {
    match c {
        '\u{ff01}'..='\u{ff5e}' => shifted(c, -0xfee0),
        '\u{ff61}'..='\u{ff9d}' => {
            let nth = u32::from(c) - 0xff61;
            HALF_WIDTH.chars().nth(nth as usize).unwrap_or(c)
        }
        '\u{30a1}'..='\u{30f6}' | '\u{30fd}'..='\u{30fe}' => shifted(c, -0x60),
        '\u{2010}'..='\u{2015}' | '\u{2212}' => '-',
        // An iPad types these for a tilde and for straight quotes.
        '\u{301c}' => '~',
        '\u{2018}' | '\u{2019}' => '\'',
        '\u{201c}' | '\u{201d}' => '"',
        c => c,
    }
}

/// A small Latin letter without its accent. A keyboard gives one character
/// and a folder name from a Mac a letter and a mark: both must match.
fn plain(c: char) -> char {
    match c {
        'à'..='å' | 'ā' | 'ă' | 'ą' | 'ǎ' => 'a',
        'ç' | 'ć' | 'ĉ' | 'ċ' | 'č' => 'c',
        'ď' => 'd',
        'è'..='ë' | 'ē' | 'ĕ' | 'ė' | 'ę' | 'ě' => 'e',
        'ĝ' | 'ğ' | 'ġ' | 'ģ' => 'g',
        'ĥ' => 'h',
        'ì'..='ï' | 'ĩ' | 'ī' | 'ĭ' | 'į' | 'ǐ' => 'i',
        'ĵ' => 'j',
        'ķ' => 'k',
        'ĺ' | 'ļ' | 'ľ' => 'l',
        'ñ' | 'ń' | 'ņ' | 'ň' => 'n',
        'ò'..='ö' | 'ō' | 'ŏ' | 'ő' | 'ǒ' | 'ơ' => 'o',
        'ŕ' | 'ŗ' | 'ř' => 'r',
        'ś' | 'ŝ' | 'ş' | 'š' | 'ș' => 's',
        'ţ' | 'ť' | 'ț' => 't',
        'ù'..='ü' | 'ũ' | 'ū' | 'ŭ' | 'ů' | 'ű' | 'ų' | 'ǔ' | 'ư' => 'u',
        'ŵ' => 'w',
        'ý' | 'ÿ' | 'ŷ' => 'y',
        'ź' | 'ż' | 'ž' => 'z',
        c => c,
    }
}

fn shifted(c: char, by: i32) -> char {
    u32::from(c)
        .checked_add_signed(by)
        .and_then(char::from_u32)
        .unwrap_or(c)
}

/// Puts a sound mark on the kana before it; one with nothing to go on is
/// left out.
fn join(out: &mut String, mark: impl Fn(char) -> Option<char>) {
    if let Some(joined) = out.chars().next_back().and_then(mark) {
        out.pop();
        out.push(joined);
    }
}

fn voiced(kana: char) -> Option<char> {
    match kana {
        'う' => Some('ゔ'),
        c if VOICED.contains(c) => Some(shifted(c, 1)),
        _ => None,
    }
}

fn semi_voiced(kana: char) -> Option<char> {
    SEMI_VOICED.contains(kana).then(|| shifted(kana, 2))
}
