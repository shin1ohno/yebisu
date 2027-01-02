//! Where an address or a path read from printed text ends when the prose
//! goes on without a blank, as Chinese, Japanese and Korean do, and which
//! words have the shape of a path.
use super::separates;

/// The byte where the address or word that starts `text` ends: at a blank or
/// quote, at full-width punctuation no address holds, or where Chinese,
/// Japanese or Korean text follows a letter or digit, as in
/// `https://a.test/pathを参照`. Such text is part of the address where it
/// starts a segment or a value (`/wiki/日本語`, `?q=日本`), and then to the end
/// of that segment (`/令和6年`), and where [`goes_on`] says so.
pub(in crate::terminal_links) fn address_end(text: &str) -> usize {
    let host = text.find("://").map(|at| at + "://".len());
    let mut in_host = host.is_some();
    // A wiki's page name, or anything after `?` or `#`: words, not a file.
    let mut in_words = false;
    // Whether this segment already holds such text, and full-width brackets
    // it opened.
    let (mut wide, mut open) = (false, 0_u32);
    let mut before = None;
    for (at, c) in text.char_indices() {
        if separates(c) || ends_clause(c) {
            return at;
        }
        if host.is_none_or(|host| at >= host) {
            match c {
                '/' | '?' | '#' => {
                    (in_host, wide) = (false, false);
                    in_words |= c != '/' || names_a_wiki(&text[..at]);
                }
                '&' | '=' => wide = false,
                _ if is_wide(c) => {
                    let after_word = before.is_some_and(|c: char| c.is_ascii_alphanumeric());
                    let inside = if in_host {
                        host_label(&text[at..])
                    } else {
                        after_word && goes_on(&text[at..], in_words)
                    };
                    // No name starts with `を`: `https://a.test/を開く`.
                    let ends = after_word || c == 'を' || closes_unopened(&text[..at]);
                    if !wide && ends && !inside {
                        return at;
                    }
                    wide = true;
                    match c {
                        '（' | '「' | '『' | '【' | '〈' | '《' | '〔' => open += 1,
                        '）' | '」' | '』' | '】' | '〉' | '》' | '〕' if open == 0 => {
                            return at;
                        }
                        '）' | '」' | '』' | '】' | '〉' | '》' | '〕' => open -= 1,
                        _ => {}
                    }
                }
                _ => {}
            }
        }
        before = Some(c);
    }
    text.len()
}

/// Full-width punctuation that ends a clause, and that no address holds.
pub(super) fn ends_clause(c: char) -> bool {
    matches!(c, '、' | '。' | '，' | '；' | '｡' | '､')
}

/// Whether `text`, an address up to a slash, names a wiki, whose page names
/// mix scripts: `https://ja.wikipedia.org/wiki/C言語`.
fn names_a_wiki(text: &str) -> bool {
    text.contains("://") && text.to_ascii_lowercase().contains("wiki")
}

/// Whether the wide text that starts `rest`, right after a letter or digit,
/// belongs to the address: it does among words (`in_words`, `?q=C言語`), and
/// where the address visibly goes on after it (`/API仕様書.html`,
/// `/v2資料/a`). Text that starts as a sentence goes on after a noun, with a
/// Japanese or Korean particle or punctuation, does not.
fn goes_on(rest: &str, in_words: bool) -> bool {
    let after = rest.trim_start_matches(is_wide);
    let run = &rest[..rest.len() - after.len()];
    let sentence = run.starts_with(
        |c| matches!(u32::from(c), 0x3000..=0x3004 | 0x3008..=0x309f | 0x30fb | 0xff00..=0xff65),
    ) || PARTICLES.contains(&run);
    let mut after = after.chars();
    let joined = matches!(after.next(), Some('/' | '.' | '-' | '_' | '%'))
        && after.next().is_some_and(char::is_alphanumeric);
    !sentence && (in_words || joined)
}

/// What Korean writes right after a noun, here an address.
const PARTICLES: [&str; 16] = [
    "을",
    "를",
    "은",
    "는",
    "이",
    "가",
    "의",
    "에",
    "에서",
    "로",
    "으로",
    "와",
    "과",
    "도",
    "입니다",
    "이다",
];

/// Whether `text` ends in a closing bracket it does not open, as in
/// `(https://a.test/x)を参照`.
fn closes_unopened(text: &str) -> bool {
    [('(', ')'), ('[', ']'), ('{', '}')]
        .into_iter()
        .any(|(open, close)| {
            text.ends_with(close) && text.matches(close).count() > text.matches(open).count()
        })
}

/// Whether the text that starts `rest` is inside a host name, as in
/// `https://example日本.jp`: cutting there would open another host.
fn host_label(rest: &str) -> bool {
    rest.trim_start_matches(is_wide)
        .strip_prefix('.')
        .is_some_and(|rest| rest.starts_with(|c: char| c.is_ascii_alphanumeric()))
}

/// Chinese, Japanese and Korean characters with their punctuation and
/// full-width forms: text written without blanks around an address.
fn is_wide(c: char) -> bool {
    matches!(u32::from(c),
        0x1100..=0x11ff
        | 0x2e80..=0x9fff
        | 0xa960..=0xa97f
        | 0xac00..=0xd7ff
        | 0xf900..=0xfaff
        | 0xfe30..=0xfe4f
        | 0xff00..=0xffef
        | 0x20000..=0x3ffff)
}

/// Whether `word` is an absolute Windows path: a drive letter with a
/// separator (`E:\a`, `C:/a`), or a server and share (`\\srv\share`).
pub(in crate::terminal_links) fn windows_path(word: &str) -> bool {
    if let Some(share) = word.strip_prefix("\\\\") {
        return share.split('\\').filter(|part| !part.is_empty()).count() >= 2;
    }
    let mut chars = word.chars();
    chars.next().is_some_and(|c| c.is_ascii_alphabetic())
        && chars.next() == Some(':')
        // `x://` is an address with a one-letter scheme.
        && matches!(chars.next(), Some('\\' | '/'))
        && chars.next() != Some('/')
}

/// Whether a printed word has the shape of a file's path. A slash alone does
/// not make one: `/help`, `and/or`, `24/7` and `example.com/docs` are words.
pub(super) fn path_like(word: &str) -> bool {
    if word.starts_with("~/") || word.starts_with("./") || word.starts_with("../") {
        return true;
    }
    let mut folders = word.split('/').filter(|part| !part.is_empty());
    let absolute = word.starts_with('/') && folders.by_ref().nth(1).is_some();
    absolute
        || word
            .rsplit_once('/')
            .is_some_and(|(_, file)| has_extension(file))
        || file_position(word)
}

/// Last labels of host names that `name:number` more likely means a port
/// for than a line: `example.com:443`.
const HOST_ENDINGS: [&str; 12] = [
    "ai", "app", "cloud", "com", "dev", "internal", "io", "jp", "lan", "local", "net", "org",
];

/// Whether `word` is a file's bare name with a place in it, as compilers
/// print one: `main.rs:12:5`, `main.rs:12`. A scheme may hold dots too, so
/// such a name would otherwise read as the scheme `main.rs`.
pub(in crate::terminal_links) fn file_position(word: &str) -> bool {
    let mut parts = word.split(':');
    let name = parts.next().unwrap_or_default();
    let numbers: Vec<_> = parts.collect();
    let named = has_extension(name) && !name.contains(['/', '@']);
    let port = numbers.len() == 1
        && name
            .rsplit_once('.')
            .is_some_and(|(_, end)| HOST_ENDINGS.contains(&end.to_ascii_lowercase().as_str()));
    named
        && !port
        && matches!(numbers.len(), 1 | 2)
        && numbers
            .iter()
            .all(|n| !n.is_empty() && n.chars().all(|c| c.is_ascii_digit()))
}

/// Whether `file` ends in an extension, with or without a line and column
/// after it: `main.rs`, `main.rs:12:3`.
fn has_extension(file: &str) -> bool {
    let name = file.split(':').next().unwrap_or_default();
    name.rsplit_once('.').is_some_and(|(_, extension)| {
        (1..=10).contains(&extension.len())
            && extension.chars().all(|c| c.is_ascii_alphanumeric())
            && extension.contains(|c: char| c.is_ascii_alphabetic())
    })
}
