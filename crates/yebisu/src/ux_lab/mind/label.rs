//! The words of an answer, and what they mean: every program and the app
//! itself word the same few answers in their own way, and a daily user takes
//! "Allow", "Yes, proceed" and "Yes" for one.
use super::question::plain;

/// What an answer to a permission question means, in any of its usual words.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Sense {
    /// Yes, this time.
    Once,
    /// Yes, and not asked again for what it names.
    Lasting,
    /// Yes, and no more questions at all.
    Auto,
    /// Not before the owner has changed it.
    Change,
    No,
    /// No, now and later.
    Never,
}

/// The words of `text` in lower case; each Japanese sign is one.
fn words(text: &str) -> Vec<String> {
    let mut words: Vec<String> = Vec::new();
    let mut open = false;
    for c in text.chars() {
        // "don't" is one word, with either sign.
        if matches!(c, '\'' | '’') {
            continue;
        }
        let letter = c.is_ascii_alphanumeric();
        match words.last_mut().filter(|_| letter && open) {
            Some(word) => word.push(c.to_ascii_lowercase()),
            None if c.is_alphanumeric() => words.push(c.to_lowercase().collect()),
            None => {}
        }
        open = letter;
    }
    words
}

/// What an answer means, when its words are ones that permission questions use.
pub(crate) fn sense(text: &str) -> Option<Sense> {
    let all = words(text);
    let first: Vec<&str> = all.iter().map(String::as_str).take(3).collect();
    let says = |phrase: &str| {
        let phrase: Vec<&str> = phrase.split(' ').collect();
        let mut runs = all.windows(phrase.len());
        runs.any(|run| run.iter().zip(&phrase).all(|(a, b)| a == b))
    };
    let lasts = [
        "dont ask again",
        "always allow",
        "accept edits",
        "all edits",
        "this session",
        "this conversation",
        "in the future",
        "all future sessions",
    ];
    let lasts = lasts.iter().any(|phrase| says(phrase));
    match first[..] {
        ["always", "deny", ..] => Some(Sense::Never),
        ["no" | "deny", ..] if says("in the future") => Some(Sense::Never),
        ["no" | "deny", ..] => Some(Sense::No),
        ["auto", "mode", ..] => Some(Sense::Auto),
        ["modify", ..] | ["edit", "first", ..] => Some(Sense::Change),
        ["yes" | "allow", ..] if says("auto mode") => Some(Sense::Auto),
        ["always", "allow", ..] => Some(Sense::Lasting),
        ["yes" | "allow", ..] if lasts => Some(Sense::Lasting),
        ["yes" | "allow"] | ["yes", "proceed" | "just", ..] | ["allow", "once", ..] => {
            Some(Sense::Once)
        }
        ["は", "い", ..] => Some(Sense::Once),
        ["い", "い", "え", ..] => Some(Sense::No),
        _ => None,
    }
}

/// Options every permission question has: a practised user looks for the one
/// wanted and does not read the others.
pub(crate) fn usual(text: &str) -> bool {
    let first = words(text).into_iter().next().unwrap_or_default();
    sense(text).is_some() || matches!(first.as_str(), "yes" | "no" | "allow")
}

/// How a label fits the option wanted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Fit {
    No,
    /// What can be read agrees, but the end is cut off.
    Cut,
    /// Other words for the same answer.
    Meaning,
    /// The beginning of it, given as a whole.
    Shorter,
    Longer,
    Exact,
}

/// Without the key a program names behind an option: "No (esc)" -> "No".
fn bare(text: &str) -> &str {
    let text = text.trim_end();
    let start = text.ends_with([')', '）']).then(|| text.rfind(['(', '（']));
    match start.flatten() {
        Some(at) if at > 0 => text[..at].trim_end(),
        _ => text,
    }
}

/// Whether `text` begins with the whole words `start`, however both are broken
/// into rows: "No, and ..." begins with "No", "Not now" does not.
fn begins(text: &str, start: &str) -> bool {
    let start = plain(start);
    let mut left = start.as_str();
    for (at, c) in text.char_indices().filter(|(_, c)| !c.is_whitespace()) {
        for small in c.to_lowercase() {
            let Some(rest) = left.strip_prefix(small) else {
                return false;
            };
            left = rest;
        }
        if left.is_empty() {
            let next = text[at + c.len_utf8()..].chars().next();
            let goes_on = next.is_some_and(|c| c.is_ascii_alphanumeric());
            return !(goes_on && c.is_ascii_alphanumeric());
        }
    }
    false
}

pub(crate) fn fit(label: &str, want: &str) -> Fit {
    let cut = label.trim_end().ends_with('…') || label.trim_end().ends_with("...");
    let clean = |text: &str| bare(text).trim_end_matches(['…', '.']).to_owned();
    let (label, want) = (clean(label), clean(want));
    let (a, b) = (plain(&label), plain(&want));
    if a.is_empty() || b.is_empty() {
        return Fit::No;
    }
    let (means, wants) = (sense(&label), sense(&want));
    if cut {
        // What is cut off can say for what the answer lasts.
        let agrees = b.starts_with(&a) || a.starts_with(&b) || (means.is_some() && means == wants);
        return if agrees { Fit::Cut } else { Fit::No };
    }
    if a == b || words(&label) == words(&want) {
        return Fit::Exact;
    }
    // "Yes" alone is not "Yes, and don't ask again".
    if means.is_some() && wants.is_some() && means != wants {
        return Fit::No;
    }
    let telling = a.chars().count() >= 10;
    if begins(&label, &want) {
        Fit::Longer
    } else if telling && begins(&want, &label) {
        Fit::Shorter
    } else if means.is_some() && means == wants {
        Fit::Meaning
    } else {
        Fit::No
    }
}

/// The option wanted among `labels`. `Err` when a cut label could be it too.
pub(crate) fn choose<'a>(
    labels: impl Iterator<Item = &'a str>,
    want: &str,
) -> Result<Option<usize>, ()> {
    let fits: Vec<Fit> = labels.map(|label| fit(label, want)).collect();
    let best = fits.iter().copied().max().unwrap_or(Fit::No);
    match best {
        Fit::No => Ok(None),
        Fit::Cut => Err(()),
        _ => Ok(fits.iter().position(|f| *f == best)),
    }
}

/// Splits the label of an answer button: "2 Yes, and ..." -> ("2", "Yes, ...").
pub(crate) fn key_and_words(label: &str) -> (Option<&str>, &str) {
    let label = label.trim();
    match label.split_once(|c: char| c.is_whitespace() || c == '.') {
        Some((key, words)) if key.len() <= 3 && key.chars().all(|c| c.is_ascii_digit()) => {
            (Some(key), words.trim())
        }
        _ => (None, label),
    }
}
