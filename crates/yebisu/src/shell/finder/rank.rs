//! Which agents, spaces and hosts half-remembered words mean, and in which
//! order. Plain data.
//!
//! Words are compared folded: letter case, full-width letters, half-width
//! kana and the two kana alphabets make no difference, so `ＡＰＩ` finds
//! `api` and `てすと` finds `テスト`. Every word must be found somewhere in
//! the row. A word is found as it is, with one slip of the finger, or as
//! letters in the right order.
use std::borrow::Cow;

/// Letters, digits and marks as compared.
pub(crate) fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        let c = match c {
            // Full-width ASCII and the wide space.
            '\u{ff01}'..='\u{ff5e}' => shift(c, 0xfee0),
            '\u{3000}' => ' ',
            // Katakana to hiragana.
            '\u{30a1}'..='\u{30f6}' => shift(c, 0x60),
            '\u{ff66}'..='\u{ff9d}' => half_width(c),
            // The voicing marks of half-width kana belong to the letter before.
            '\u{ff9e}' | '\u{ff9f}' => {
                let by = if c == '\u{ff9e}' { 1 } else { 2 };
                match out.pop() {
                    Some('う') if by == 1 => 'ゔ',
                    Some(last) => char::from_u32(last as u32 + by).unwrap_or(last),
                    None => continue,
                }
            }
            c => c,
        };
        out.extend(c.to_lowercase());
    }
    out
}

fn shift(c: char, by: u32) -> char {
    char::from_u32(c as u32 - by).unwrap_or(c)
}

/// `ｱ` and its row as hiragana, in the order of U+FF66.
fn half_width(c: char) -> char {
    const KANA: &str = "をぁぃぅぇぉゃゅょっーあいうえおかきくけこさしすせそたちつてとなにぬねのはひふへほまみむめもやゆよらりるれろわん";
    KANA.chars()
        .nth((c as u32).saturating_sub(0xff66) as usize)
        .unwrap_or(c)
}

/// A text of a row, folded, and how much finding a word in it counts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Text {
    folded: String,
    weight: u32,
}

impl Text {
    /// The agent's title, or a space's or host's own name.
    pub(crate) fn title(text: &str) -> Self {
        Self::new(text, 8)
    }
    /// Where it is: the space and the host.
    pub(crate) fn place(text: &str) -> Self {
        Self::new(text, 4)
    }
    /// The folder of its space.
    pub(crate) fn folder(text: &str) -> Self {
        Self::new(text, 2)
    }
    fn new(text: &str, weight: u32) -> Self {
        Self {
            folded: fold(text),
            weight,
        }
    }
}

/// How one row answers a query; the greater, the better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Match {
    /// The query is the whole title.
    exact: bool,
    /// Every word stands in the row as typed.
    plain: bool,
    score: u32,
}

/// Words start after these.
fn boundary(c: char) -> bool {
    !c.is_alphanumeric()
}

/// How well `word` is found in `text`: 0 is not at all, 100 is all of it.
/// The flag is false when the word was only guessed.
fn found(word: &str, text: &str) -> (u32, bool) {
    if word == text {
        return (100, true);
    }
    if text.starts_with(word) {
        return (90, true);
    }
    let mut inside = false;
    for (at, _) in text.match_indices(word) {
        if text[..at].chars().next_back().is_none_or(boundary) {
            return (80, true);
        }
        inside = true;
    }
    if inside {
        return (60, true);
    }
    let length = word.chars().count();
    // Guesses need a word that is hard to meet by chance.
    if length >= 4 && text.split(boundary).any(|part| slip(word, part)) {
        return (40, false);
    }
    if length >= 3 && scattered(word, text) {
        return (20, false);
    }
    (0, false)
}

/// Whether `part` begins with `word` but for one letter missing, too much,
/// changed, or two swapped.
fn slip(word: &str, part: &str) -> bool {
    let (word, part): (Vec<char>, Vec<char>) = (word.chars().collect(), part.chars().collect());
    // The first letter is rarely the wrong one.
    if part.len() + 1 < word.len() || word.first() != part.first() {
        return false;
    }
    let same = word.iter().zip(&part).take_while(|(a, b)| a == b).count();
    let (rest, left) = (&word[same..], &part[same..]);
    rest.len() <= 1
        || left.starts_with(&rest[1..])
        || (!left.is_empty() && (left[1..].starts_with(&rest[1..]) || left[1..].starts_with(rest)))
        || (left.len() >= 2
            && rest[0] == left[1]
            && rest[1] == left[0]
            && left[2..].starts_with(&rest[2..]))
}

/// The letters of `word` in order within one name, each run beginning a
/// word or following the last: `yb` alone never finds, `apitst` finds
/// "api tests".
fn scattered(word: &str, text: &str) -> bool {
    let text: Vec<char> = text.chars().collect();
    let mut at = 0;
    let mut gaps = 0;
    for c in word.chars() {
        let Some(step) = text[at..].iter().position(|t| *t == c) else {
            return false;
        };
        gaps += usize::from(step > 0);
        at += step + 1;
    }
    gaps * 2 <= word.chars().count()
}

/// How a row of `texts` answers `query`; `None` when it does not.
pub(crate) fn answer(query: &str, texts: &[Text]) -> Option<Match> {
    let query = fold(query.trim());
    let mut plain = true;
    let mut score = 0;
    for word in query.split_whitespace() {
        // A word that stands in the row as typed beats every guess.
        let best = texts
            .iter()
            .map(|text| {
                let (how, plain) = found(word, &text.folded);
                (plain, how * text.weight)
            })
            .max()
            .filter(|(_, points)| *points > 0)?;
        plain &= best.0;
        score += best.1;
    }
    // Words that also stand together as typed mean this row more.
    let phrase = |text: &Text| query.contains(' ') && text.folded.contains(&query);
    if texts.iter().any(phrase) {
        score += 400;
    }
    Some(Match {
        exact: texts.first().is_some_and(|title| title.folded == query),
        plain,
        score,
    })
}

/// What `order` needs to know of a row.
pub(crate) trait Row {
    fn texts(&self) -> Cow<'_, [Text]>;
    /// It waits for the owner now.
    fn waits(&self) -> bool;
}

/// The rows `query` means, best first: a whole title, then what waits, then
/// the better match; guesses after everything found as typed. An empty
/// query keeps every row in its order, waiting ones first.
pub(crate) fn order<R: Row>(rows: &[R], query: &str) -> Vec<usize> {
    let mut found: Vec<(Match, bool, usize)> = rows
        .iter()
        .enumerate()
        .filter_map(|(index, row)| Some((answer(query, &row.texts())?, row.waits(), index)))
        .collect();
    let empty = query.trim().is_empty();
    found.sort_by_key(|(how, waits, index)| {
        let exact = how.exact && !empty;
        (!exact, !how.plain, !waits, u32::MAX - how.score, *index)
    });
    found.into_iter().map(|(_, _, index)| index).collect()
}

#[cfg(test)]
#[path = "rank_tests.rs"]
mod checks;
