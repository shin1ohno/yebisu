//! Whether a line that was submitted to a shell asks for another one: then
//! the shell itself reads next, and no command can have started.

use std::hash::{DefaultHasher, Hash, Hasher};

/// What the lines so far left open.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Open {
    quote: Option<char>,
    /// The word that ends a here-document, as a hash.
    word: Option<u64>,
    /// The line ends in the middle of a command.
    joined: bool,
    /// Loops and conditions that wait for their end.
    blocks: u8,
}

fn hash(text: &str) -> u64 {
    let mut hasher = DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Open {
    pub(crate) fn is_open(self) -> bool {
        self.quote.is_some() || self.word.is_some() || self.joined || self.blocks > 0
    }

    /// What is open after `line`, in the syntax that bash and zsh share.
    pub(crate) fn then(self, line: &str) -> Self {
        if let Some(word) = self.word {
            return if hash(line.trim_start_matches('\t')) == word {
                Self { word: None, ..self }
            } else {
                self
            };
        }
        let mut next = Self {
            quote: self.quote,
            blocks: self.blocks,
            ..Self::default()
        };
        // The words that are not in quotes.
        let mut bare = String::new();
        let mut before = ' ';
        let mut chars = line.char_indices();
        while let Some((at, c)) = chars.next() {
            match (next.quote, c) {
                (Some('\''), '\'') => next.quote = None,
                (Some('\''), _) => {}
                (_, '\\') => {
                    if chars.next().is_none() {
                        next.joined = true;
                        return next;
                    }
                }
                (Some(quote), _) if quote == c => next.quote = None,
                (Some(_), _) => {}
                (None, '\'' | '"' | '`') => next.quote = Some(c),
                (None, '#') if before.is_whitespace() => break,
                (None, '<') => {
                    let rest = line.get(at..).unwrap_or_default();
                    let arrows = rest.chars().take_while(|c| *c == '<').count();
                    // `<<<` is a here-string.
                    if arrows == 2 && next.word.is_none() {
                        next.word = rest.get(2..).and_then(here_word);
                    }
                    if arrows > 1 {
                        chars.nth(arrows - 2);
                    }
                }
                (None, _) => bare.push(c),
            }
            before = c;
        }
        if next.quote.is_some() {
            // The quote goes on; what it holds is not a here-document.
            next.word = None;
            return next;
        }
        let line = bare.trim_end();
        next.joined = line.ends_with('|') || line.ends_with("&&");
        next.blocks = blocks(next.blocks, line);
        next
    }
}

/// How many loops and conditions are open after `line`, a line without its
/// quotes. A word counts only where a command begins.
fn blocks(mut open: u8, line: &str) -> u8 {
    let spaced = line.replace(';', " ; ");
    let mut begins = true;
    for word in spaced.split_whitespace() {
        if begins {
            match word {
                "for" | "while" | "until" | "select" | "if" | "case" => {
                    open = open.saturating_add(1);
                }
                "done" | "fi" | "esac" => open = open.saturating_sub(1),
                _ => {}
            }
        }
        begins = matches!(
            word,
            ";" | "do" | "then" | "else" | "|" | "||" | "&&" | "{" | "!"
        );
    }
    open
}

/// The end word in what follows `<<`: `WORD`, `-WORD` or `'WORD'`.
fn here_word(text: &str) -> Option<u64> {
    let rest = text.strip_prefix('-').unwrap_or(text).trim_start();
    let word: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && !";&|<>()".contains(*c))
        .filter(|c| !matches!(c, '\'' | '"' | '\\'))
        .collect();
    (!word.is_empty()).then(|| hash(&word))
}

#[cfg(test)]
#[path = "unfinished_tests.rs"]
mod tests;
