//! The words of an SSH config line, and its patterns.
use crate::{Error, Result};

/// The lines of a file or a paste. Notes writes a soft return as U+2028, and
/// some editors end a line with a carriage return only.
pub(super) fn lines(text: &str) -> impl Iterator<Item = &str> {
    text.strip_prefix('\u{feff}')
        .unwrap_or(text)
        .split(['\n', '\r', '\u{2028}', '\u{2029}'])
}

/// One line as a lower-case keyword and its arguments. `None` when it has no
/// keyword; `Some(Err)` when a quote is not closed.
pub(super) fn line(text: &str) -> Option<(String, Result<Vec<String>>)> {
    let text = text.trim();
    if text.is_empty() || text.starts_with('#') {
        return None;
    }
    let end = text
        .find(|c: char| c.is_whitespace() || c == '=')
        .unwrap_or(text.len());
    let (keyword, rest) = text.split_at(end);
    let rest = rest.trim_start();
    let rest = rest.strip_prefix('=').unwrap_or(rest);
    Some((keyword.to_ascii_lowercase(), words(rest)))
}

/// Words between spaces. Quotes group, a backslash keeps a quote, a backslash
/// or a space, and `#` before a word starts a comment.
fn words(text: &str) -> Result<Vec<String>> {
    let mut words = Vec::new();
    let mut word: Option<String> = None;
    let mut quote: Option<char> = None;
    let mut chars = text.chars().peekable();
    while let Some(c) = chars.next() {
        let escaped = (c == '\\')
            .then(|| {
                chars.next_if(|&next| {
                    matches!(next, '\\' | '"' | '\'') || (next == ' ' && quote.is_none())
                })
            })
            .flatten();
        match (escaped, quote) {
            (Some(kept), _) => word.get_or_insert_default().push(kept),
            (None, Some(open)) if c == open => quote = None,
            (None, None) if matches!(c, '"' | '\'') => {
                quote = Some(c);
                word.get_or_insert_default();
            }
            (None, None) if c.is_whitespace() => words.extend(word.take()),
            (None, None) if c == '#' && word.is_none() => break,
            _ => word.get_or_insert_default().push(c),
        }
    }
    if quote.is_some() {
        return Err(Error::Invalid("a quoted value"));
    }
    words.extend(word);
    Ok(words)
}

/// Work left for comparing patterns, so a file made to backtrack cannot hold
/// the worker that reads it.
#[derive(Debug)]
pub(super) struct Steps(usize);

impl Steps {
    /// Far more than a real config needs: 256 names against 60,000 patterns.
    const LIMIT: usize = 16_000_000;

    pub(super) fn new() -> Self {
        Self(Self::LIMIT)
    }

    pub(super) fn spend(&mut self) -> Result<()> {
        self.0 = self.0.checked_sub(1).ok_or(Error::TooLarge {
            what: "the work to read the SSH config",
            limit: Self::LIMIT,
        })?;
        Ok(())
    }
}

/// One word of a `Host` line.
#[derive(Debug)]
pub(super) struct Pattern {
    text: String,
    /// `!pattern`: a match switches the whole line off.
    pub(super) negated: bool,
}

impl Pattern {
    pub(super) fn new(word: &str) -> Self {
        let text = word.strip_prefix('!');
        Self {
            negated: text.is_some(),
            text: text.unwrap_or(word).to_owned(),
        }
    }

    /// The name this word gives a machine: not a wildcard, not a negation.
    pub(super) fn name(&self) -> Option<&str> {
        (!self.negated && !self.text.is_empty() && !self.text.contains(['*', '?', '!']))
            .then_some(self.text.as_str())
    }

    /// Whether `name` matches, where `*` is any run and `?` one character.
    pub(super) fn matches(&self, name: &str, steps: &mut Steps) -> Result<bool> {
        steps.spend()?;
        if !self.text.contains(['*', '?']) {
            return Ok(self.text == name);
        }
        let mut pattern = self.text.chars();
        let mut rest = name.chars();
        // Where to go back to: after the last `*`, and the text it may skip.
        let mut star = None;
        loop {
            steps.spend()?;
            let before = rest.clone();
            match (pattern.next(), rest.next()) {
                (Some('*'), _) => {
                    rest = before;
                    star = Some((pattern.clone(), rest.clone()));
                }
                (None, None) => return Ok(true),
                (Some(p), Some(c)) if p == '?' || p == c => {}
                _ => {
                    let Some((after, skipped)) = &mut star else {
                        return Ok(false);
                    };
                    if skipped.next().is_none() {
                        return Ok(false);
                    }
                    pattern = after.clone();
                    rest = skipped.clone();
                }
            }
        }
    }
}
