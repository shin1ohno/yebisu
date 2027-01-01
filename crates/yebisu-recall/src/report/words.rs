//! Small helpers over rows of a screen: frames, gutters, clipping.

use unicode_width::UnicodeWidthStr;

/// Characters of one quote. Long enough for a sentence, short enough that a
/// night of quotes stays small.
pub(super) const QUOTE: usize = 160;
/// Characters of a name.
const NAME: usize = 60;

/// What stands in front of a row in an agent's transcript.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Bullet {
    /// The agent speaks or calls a tool.
    Message,
    /// A tool answers.
    Answer,
    /// A person typed this, or may type here.
    Prompt,
    /// A turn's spinner or its footer.
    Spinner,
}

/// Lines, blocks and shades that programs draw frames with.
pub(super) fn is_frame(c: char) -> bool {
    matches!(c, '\u{2500}'..='\u{259f}')
}

/// Characters that act instead of being read: they move a terminal's cursor,
/// write its clipboard, or turn the reading order of a line around. Words from
/// a recording go to other terminals and other screens, so they never pass.
pub(super) fn is_unsafe(c: char) -> bool {
    c.is_control()
        || matches!(
            c,
            '\u{61c}'
                | '\u{200e}'
                | '\u{200f}'
                | '\u{2028}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

/// The first `limit` characters that can be read, on one line.
fn readable(text: &str, limit: usize) -> String {
    let mut clean = String::new();
    let mut left = limit;
    for c in text.trim_start().chars() {
        let c = match c {
            '\t' | '\n' | '\r' | '\u{85}' | '\u{2028}' | '\u{2029}' => ' ',
            _ if is_unsafe(c) => continue,
            _ => c,
        };
        if left == 0 {
            break;
        }
        left -= 1;
        clean.push(c);
    }
    clean.truncate(clean.trim_end().len());
    clean
}

/// The text as evidence is compared: without blanks and frames, for a
/// program may have broken it over framed rows.
pub(super) fn squeeze(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_whitespace() && !is_unsafe(*c) && !is_frame(*c))
        .collect()
}

/// A row without its frame and without a panel to its right.
pub(super) fn main_column(row: &str) -> &str {
    split_column(row).0
}

/// The same, with the column at which the panel begins.
pub(super) fn split_column(row: &str) -> (&str, Option<usize>) {
    let row = row.trim_end();
    let inner = row.trim_start();
    // A box around the text, not a table: one bar at each end.
    let framed = inner
        .strip_prefix(['│', '┃', '║'])
        .map(|rest| rest.strip_prefix(' ').unwrap_or(rest));
    let row = framed.unwrap_or(row);
    let mut blanks = 0;
    for (at, c) in row.char_indices() {
        match c {
            ' ' => blanks += 1,
            '│' | '┃' | '║' if blanks >= 2 && at > blanks => {
                return (row[..at].trim_end(), Some(row[..at].width()));
            }
            _ => blanks = 0,
        }
    }
    let row = row.strip_suffix(['│', '┃', '║']).unwrap_or(row).trim_end();
    (row, None)
}

/// Columns that a program may leave free at the right of its text.
const EDGE: usize = 8;

/// Whether a program broke one line between two rows: the next word did not
/// fit any more. Rows that merely stand below each other are two sentences,
/// and gluing them together would make a quote that nobody wrote. `cols` is
/// the width there was, 0 when nobody knows.
pub(super) fn wrapped(row: &str, next: &str, cols: usize) -> bool {
    let next = next.trim_start();
    let word = match next.chars().next() {
        None => return false,
        // Some break Japanese between any two characters. Others take it for one
        // word up to the next blank, and leave half a row free before it.
        Some(_) => next.split(' ').next().map_or(0, UnicodeWidthStr::width),
    };
    cols == 0 || row.trim_end().width() + 1 + word + EDGE >= cols
}

/// Splits what an agent's transcript puts in front of a row from its text.
pub(super) fn bullet(row: &str) -> (Option<Bullet>, &str) {
    let text = row.trim_start();
    let Some(first) = text.chars().next() else {
        return (None, "");
    };
    let kind = match first {
        '●' | '⏺' | '•' => Bullet::Message,
        '⎿' | '└' => Bullet::Answer,
        '❯' | '›' | '>' => Bullet::Prompt,
        '✻' | '✳' | '✶' | '✢' | '✽' | '✺' | '∗' | '·' | '∴' => Bullet::Spinner,
        _ => return (None, text),
    };
    let rest = &text[first.len_utf8()..];
    // `>>>`, `>=` and `•text` are not gutters.
    if rest.is_empty() || rest.starts_with([' ', '\u{a0}']) {
        (Some(kind), rest.trim_start_matches([' ', '\u{a0}']))
    } else {
        (None, text)
    }
}

/// Codex marks its rows with another dot than Claude Code.
pub(super) fn is_codex(row: &str) -> bool {
    row.trim_start().starts_with('•')
}

/// The text of a row behind any gutter.
pub(super) fn bare(row: &str) -> &str {
    bullet(main_column(row)).1
}

/// A row that only draws a line.
pub(super) fn is_rule(row: &str) -> bool {
    let row = row.trim();
    row.chars().take(8).count() == 8 && row.chars().all(is_frame)
}

/// The first `limit` characters, cut where nothing is lost but the end.
pub(super) fn clip(text: &str, limit: usize) -> &str {
    text.char_indices()
        .nth(limit)
        .map_or(text, |(at, _)| text[..at].trim_end())
}

/// Characters of what an agent says in one piece.
pub(super) const PASSAGE: usize = 240;

/// The same as a quote, for a sentence or two of an agent.
pub(super) fn passage(text: &str) -> String {
    readable(text, PASSAGE)
}

/// Words behind which so many points were left out: `The list is sorted. …+3`.
pub(super) fn with_more(text: &str, left: usize) -> String {
    match left {
        0 => text.to_owned(),
        left => format!("{text} …+{left}"),
    }
}

/// The words without that sign, and the number in it.
pub(super) fn without_more(text: &str) -> (&str, usize) {
    let split = text.rsplit_once(" …+");
    split
        .and_then(|(text, left)| Some((text, left.parse().ok()?)))
        .unwrap_or((text, 0))
}

pub(super) fn quote(text: &str) -> String {
    readable(text, QUOTE)
}

/// A name on one row; what was cut off is marked, for it is not a quote.
pub(super) fn name(text: &str) -> String {
    let line = text
        .split(['\n', '\r'])
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or_default();
    // Twice as much, for the first character behind the cut may be a blank.
    let line = readable(line, 2 * NAME);
    let short = clip(&line, NAME);
    if short.len() < line.len() {
        format!("{short}…")
    } else {
        line
    }
}

/// Appends a row to a paragraph a program wrapped: a blank between words, none
/// between Japanese characters.
pub(super) fn join(paragraph: &mut String, row: &str) {
    let row = row.trim();
    let wide = |c: Option<char>| c.is_some_and(|c| c >= '\u{2e80}');
    let together = wide(paragraph.chars().next_back())
        // Where a sentence ends, the next one begins behind a blank.
        || wide(row.chars().next()) && !paragraph.ends_with(['.', '?', '!', ':']);
    if !paragraph.is_empty() && !together {
        paragraph.push(' ');
    }
    paragraph.push_str(row);
}

/// The same for a row that `before` ran into at the edge of a screen of `cols`
/// columns. A word that is longer than a row, such as a Japanese sentence
/// without blanks, is broken anywhere, also inside an id.
pub(super) fn join_broken(paragraph: &mut String, before: &str, row: &str, cols: usize) {
    let tail = paragraph.rsplit(' ').next().unwrap_or_default().width();
    let head = row.trim().split(' ').next().unwrap_or_default().width();
    let room = cols.saturating_sub(EDGE / 2);
    let full = before.trim_end().width() + 1 >= cols;
    if cols > 0 && full && tail + head > room {
        paragraph.push_str(row.trim());
    } else {
        join(paragraph, row);
    }
}

/// The sentences of a paragraph, with their marks.
pub(super) fn sentences(text: &str) -> impl Iterator<Item = &str> {
    let mut rest = text.trim();
    std::iter::from_fn(move || {
        if rest.is_empty() {
            return None;
        }
        let mut end = rest.len();
        for (at, c) in rest.char_indices() {
            let after = at + c.len_utf8();
            let stop = match c {
                '。' | '？' | '！' => true,
                '.' | '?' | '!' => rest[after..].starts_with([' ', '\n']),
                _ => false,
            };
            if stop {
                end = after;
                break;
            }
        }
        let (sentence, left) = rest.split_at(end);
        rest = left.trim_start();
        Some(sentence.trim())
    })
}

/// Japanese asks without a question mark: `マージしてよいですか。`
const ASKING: [&str; 8] = [
    "ですか",
    "ますか",
    "ませんか",
    "でしょうか",
    "ましょうか",
    "だろうか",
    "いいか",
    "よいか",
];

pub(super) fn is_question(sentence: &str) -> bool {
    let end = sentence.trim_end_matches(['"', '\'', ')', '*', '`', '」', '）', ' ']);
    end.ends_with(['?', '？']) || {
        let end = end.trim_end_matches(['。', '．', '.', '…']);
        ASKING.iter().any(|words| end.ends_with(words))
    }
}

/// `- one thing`, or `1. one thing`.
pub(super) fn is_item(text: &str) -> bool {
    text.starts_with("- ") || text.starts_with("* ") || choice(text).is_some()
}

/// The words of an item behind its dash.
pub(super) fn without_dash(text: &str) -> &str {
    let text = text.trim_start();
    let inner = text.strip_prefix("- ").or_else(|| text.strip_prefix("* "));
    inner.unwrap_or(text).trim_start()
}

/// `1. Yes`, one choice of a dialog.
pub(super) fn choice(text: &str) -> Option<(u32, &str)> {
    let number = leading_number(text)?;
    let rest = text.trim_start_matches(|c: char| c.is_ascii_digit());
    let label = rest.strip_prefix(['.', ')'])?.trim();
    (number <= 20 && !label.is_empty()).then_some((number, label))
}

/// The number in front of `text`, digits only.
pub(super) fn leading_number(text: &str) -> Option<u32> {
    let digits = text.len() - text.trim_start_matches(|c: char| c.is_ascii_digit()).len();
    text[..digits].parse().ok()
}

/// The number right before `word`, as in `3 failed`.
pub(super) fn count_before(text: &str, word: &str) -> Option<u32> {
    let mut last = None;
    for part in text.split(|c: char| c.is_whitespace() || matches!(c, ',' | '|' | ';' | '(' | ')'))
    {
        if part.is_empty() {
            continue;
        }
        if part.trim_end_matches(['.', ':', '!']) == word {
            return last;
        }
        last = part.parse().ok();
    }
    None
}

/// The file name of a program's path.
pub(super) fn base_name(path: &str) -> &str {
    path.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or(path)
}

#[cfg(test)]
#[path = "words_tests.rs"]
mod tests;
