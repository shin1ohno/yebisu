//! Colours for lines of code: one pass over each line, no recursion and no
//! regular expression, so hostile text costs what its length costs.
use super::language::{Language, Names, Rules};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Colour {
    Comment,
    Keyword,
    /// A key, a target or a table's name.
    Name,
    /// A number or a version.
    Number,
    Text,
}

/// Coloured stretches of one line, in order, without overlap.
pub(crate) type Colours = Vec<(Range<usize>, Colour)>;

/// Reads the lines of one file in order; it remembers what a line left open.
#[derive(Debug)]
pub(crate) struct Lexer {
    language: Language,
    rules: Rules,
    /// The end mark of a block comment or a long text that is still open.
    open: Option<(&'static str, Colour)>,
}

fn word_char(ch: char) -> bool {
    ch.is_alphanumeric() || ch == '_'
}

/// The bytes at the start of `text` that satisfy `keep`.
fn run(text: &str, keep: impl Fn(char) -> bool) -> usize {
    text.find(|ch| !keep(ch)).unwrap_or(text.len())
}

/// The bytes to the end of a text that `quote` opened, `text` starting after
/// it; to the end of the line when it does not end.
fn quoted(text: &str, quote: char) -> usize {
    let mut chars = text.char_indices();
    while let Some((at, ch)) = chars.next() {
        if ch == '\\' {
            chars.next();
        } else if ch == quote {
            return at + ch.len_utf8();
        }
    }
    text.len()
}

impl Lexer {
    pub(crate) fn new(language: Language) -> Self {
        Self {
            language,
            rules: language.rules(),
            open: None,
        }
    }

    pub(crate) fn line(&mut self, line: &str) -> Colours {
        let mut colours = Colours::new();
        if self.language == Language::Plain {
            return colours;
        }
        let mut at = 0;
        if let Some((mark, colour)) = self.open {
            at = match line.find(mark) {
                Some(end) => {
                    self.open = None;
                    end + mark.len()
                }
                None => line.len(),
            };
            colours.push((0..at, colour));
        } else if let Some(name) = self.name(line) {
            at = name.end;
            colours.push((name, Colour::Name));
        }
        // The first word may still be a keyword.
        let mut first = colours.is_empty();
        let mut previous = line[..at].chars().next_back().unwrap_or(' ');
        while let Some(ch) = line[at..].chars().next() {
            let rest = &line[at..];
            let (taken, colour) = self.token(rest, ch, previous, first);
            if let Some(colour) = colour {
                colours.push((at..at + taken, colour));
            }
            first &= ch.is_whitespace();
            at += taken;
            previous = line[..at].chars().next_back().unwrap_or(' ');
        }
        colours
    }

    /// The token `rest` starts with: its bytes and colour.
    fn token(
        &mut self,
        rest: &str,
        ch: char,
        previous: char,
        first: bool,
    ) -> (usize, Option<Colour>) {
        let rules = self.rules;
        let comment = rules.comments.iter().any(|mark| {
            // `#` inside a word, as in `a#b` or `$#`, is no comment.
            rest.starts_with(mark) && (*mark != "#" || previous.is_whitespace())
        });
        // A Dockerfile's comment is a whole line.
        if comment && (first || self.language != Language::Dockerfile) {
            return (rest.len(), Some(Colour::Comment));
        }
        if let Some((start, end)) = rules.block
            && rest.starts_with(start)
        {
            return (
                self.long(rest, start, end, Colour::Comment),
                Some(Colour::Comment),
            );
        }
        if let Some(mark) = rules
            .long_quotes
            .iter()
            .find(|mark| rest.starts_with(**mark))
        {
            return (
                self.long(rest, mark, mark, Colour::Text),
                Some(Colour::Text),
            );
        }
        if rules.quotes.contains(&ch) && !(ch == '\'' && self.apostrophe(rest, previous)) {
            return (1 + quoted(&rest[1..], ch), Some(Colour::Text));
        }
        if self.language == Language::GoMod && ch == 'v' && !word_char(previous) {
            let version = run(rest, |ch| ch.is_ascii_alphanumeric() || ".-+".contains(ch));
            if rest[1..].starts_with(|next: char| next.is_ascii_digit()) {
                return (version, Some(Colour::Number));
            }
        }
        if ch.is_ascii_digit() {
            let number = run(rest, |ch| ch.is_ascii_alphanumeric() || "._".contains(ch));
            return (number, Some(Colour::Number));
        }
        if word_char(ch) {
            let length = run(rest, word_char);
            let word = &rest[..length];
            let known = if self.language == Language::Dockerfile {
                rules
                    .keywords
                    .iter()
                    .any(|key| key.eq_ignore_ascii_case(word))
            } else {
                rules.keywords.contains(&word)
            };
            let colour = (known && (first || !rules.first_word)).then_some(Colour::Keyword);
            return (length, colour);
        }
        (ch.len_utf8(), None)
    }

    /// The bytes of a comment or text from `start` to `end`, which a later
    /// line may hold.
    fn long(&mut self, rest: &str, start: &str, end: &'static str, colour: Colour) -> usize {
        match rest[start.len()..].find(end) {
            Some(at) => start.len() + at + end.len(),
            None => {
                self.open = Some((end, colour));
                rest.len()
            }
        }
    }

    /// Whether the `'` that `rest` starts with quotes nothing: a lifetime in
    /// Rust, or an apostrophe in a word.
    fn apostrophe(&self, rest: &str, previous: char) -> bool {
        if self.language == Language::Rust {
            let mut chars = rest.chars().skip(1);
            let escaped = chars.next() == Some('\\');
            return !escaped && chars.next() != Some('\'');
        }
        word_char(previous)
    }

    /// The name a line starts with, where the language has such names.
    fn name(&self, line: &str) -> Option<Range<usize>> {
        let start = run(line, char::is_whitespace);
        let text = &line[start..];
        let length = match self.rules.names {
            Names::None => return None,
            Names::Before(mark) => {
                if self.language == Language::Toml && text.starts_with('[') {
                    text.rfind(']')? + 1
                } else {
                    // `- key: value` names `key`.
                    let list = if text.starts_with("- ") { 2 } else { 0 };
                    let key = &text[list..];
                    let length = match key.chars().next() {
                        Some(quote @ ('"' | '\'')) => 1 + quoted(&key[1..], quote),
                        _ => run(key, |ch| word_char(ch) || "-./$".contains(ch)),
                    };
                    let after = key[length..].trim_start();
                    if length == 0 || !after.starts_with(mark) {
                        return None;
                    }
                    return Some(start + list..start + list + length);
                }
            }
            Names::Target => {
                let length = run(text, |ch| !ch.is_whitespace() && !":=#".contains(ch));
                let colon = text.find(':').filter(|at| !text[at + 1..].starts_with('='));
                let after = text[length..].trim_start();
                let assigned = ["=", "+=", "?="].iter().any(|mark| after.starts_with(mark));
                let keyword = self.rules.keywords.contains(&&text[..length]);
                if start > 0 || length == 0 || colon.is_none() || assigned || keyword {
                    return None;
                }
                length
            }
        };
        Some(start..start + length)
    }
}

#[cfg(test)]
#[path = "lexer_tests.rs"]
mod tests;
