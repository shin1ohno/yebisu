//! Colours for code, a line at a time. A string that does not end on its line
//! has no colour, so a misread sign never colours the lines after it; a
//! language that is not here is plain, never coloured as another one.
use super::{Look, Part};
use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Word {
    Keyword,
    Text,
    Comment,
    Number,
}

/// What a language's words look like.
#[derive(Default)]
struct Rules {
    names: &'static [&'static str],
    keywords: &'static [&'static str],
    /// The signs that begin a comment up to the end of the line.
    comment: &'static str,
    /// `/* */` comments.
    blocks: bool,
    quotes: &'static str,
    /// Texts over several lines; they are left plain.
    long_quote: Option<&'static str>,
    /// A `'` may also begin a lifetime.
    lifetimes: bool,
}

const LANGUAGES: &[Rules] = &[
    Rules {
        names: &[
            "cjs",
            "cts",
            "javascript",
            "js",
            "jsx",
            "mjs",
            "mts",
            "ts",
            "tsx",
            "typescript",
        ],
        keywords: &[
            "abstract",
            "as",
            "async",
            "await",
            "break",
            "case",
            "catch",
            "class",
            "const",
            "continue",
            "debugger",
            "declare",
            "default",
            "delete",
            "do",
            "else",
            "enum",
            "export",
            "extends",
            "false",
            "finally",
            "for",
            "from",
            "function",
            "if",
            "implements",
            "import",
            "in",
            "instanceof",
            "interface",
            "keyof",
            "let",
            "namespace",
            "new",
            "null",
            "of",
            "private",
            "protected",
            "public",
            "readonly",
            "return",
            "satisfies",
            "static",
            "super",
            "switch",
            "this",
            "throw",
            "true",
            "try",
            "type",
            "typeof",
            "undefined",
            "var",
            "void",
            "while",
            "with",
            "yield",
        ],
        comment: "//",
        blocks: true,
        quotes: "\"'",
        long_quote: Some("`"),
        lifetimes: false,
    },
    Rules {
        names: &["rs", "rust"],
        keywords: &[
            "Self", "as", "async", "await", "break", "const", "continue", "crate", "dyn", "else",
            "enum", "extern", "false", "fn", "for", "if", "impl", "in", "let", "loop", "match",
            "mod", "move", "mut", "pub", "ref", "return", "self", "static", "struct", "super",
            "trait", "true", "type", "unsafe", "use", "where", "while",
        ],
        comment: "//",
        blocks: true,
        quotes: "\"'",
        long_quote: None,
        lifetimes: true,
    },
    Rules {
        names: &["py", "python"],
        keywords: &[
            "False", "None", "True", "and", "as", "assert", "async", "await", "break", "class",
            "continue", "def", "del", "elif", "else", "except", "finally", "for", "from", "global",
            "if", "import", "in", "is", "lambda", "nonlocal", "not", "or", "pass", "raise",
            "return", "try", "while", "with", "yield",
        ],
        comment: "#",
        blocks: false,
        quotes: "\"'",
        long_quote: Some("\"\"\""),
        lifetimes: false,
    },
    Rules {
        names: &["go", "golang"],
        keywords: &[
            "break",
            "case",
            "chan",
            "const",
            "continue",
            "default",
            "defer",
            "else",
            "fallthrough",
            "false",
            "for",
            "func",
            "go",
            "if",
            "import",
            "interface",
            "map",
            "nil",
            "package",
            "range",
            "return",
            "select",
            "struct",
            "switch",
            "true",
            "type",
            "var",
        ],
        comment: "//",
        blocks: true,
        quotes: "\"'",
        long_quote: Some("`"),
        lifetimes: false,
    },
    Rules {
        names: &["bash", "sh", "shell", "zsh"],
        keywords: &[
            "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if",
            "in", "local", "return", "then", "while",
        ],
        comment: "#",
        blocks: false,
        quotes: "\"'",
        long_quote: None,
        lifetimes: false,
    },
    Rules {
        names: &["json", "json5", "jsonc", "toml", "yaml", "yml"],
        keywords: &["false", "null", "true"],
        comment: "#",
        blocks: false,
        quotes: "\"",
        long_quote: Some("\"\"\""),
        lifetimes: false,
    },
];

/// The parts of `text` in `language`; `None` for one that is not known.
pub(super) fn parts(language: &str, text: &str) -> Option<Vec<Part>> {
    let mut parts: Vec<Part> = Vec::new();
    let mut end = 0;
    let mut push = |to: usize, word: Option<Word>| {
        if to > end {
            let look = Look {
                word,
                ..Look::default()
            };
            parts.push(Part {
                len: to - end,
                look,
            });
            end = to;
        }
    };
    for (range, word) in words(language, text)? {
        push(range.start, None);
        push(range.end, Some(word));
    }
    push(text.len(), None);
    Some(parts)
}

/// The coloured words of `text`, in order.
fn words(language: &str, text: &str) -> Option<Vec<(Range<usize>, Word)>> {
    let known = |rules: &&Rules| rules.names.iter().any(|n| n.eq_ignore_ascii_case(language));
    let rules = LANGUAGES.iter().find(known)?;
    let mut lexer = Lexer {
        rules,
        text,
        at: 0,
        words: Vec::new(),
        comment_end: None,
        unclosed: Vec::new(),
    };
    while lexer.at < text.len() {
        lexer.line();
    }
    Some(lexer.words)
}

struct Lexer<'a> {
    rules: &'a Rules,
    text: &'a str,
    at: usize,
    words: Vec<(Range<usize>, Word)>,
    /// The next `*/`, once it was looked for; `None` inside when there is none.
    comment_end: Option<Option<usize>>,
    /// Up to here nothing closes a quote of this sign, nor a template: a sign
    /// is not looked for again from each place on the line.
    unclosed: Vec<(char, usize)>,
}

fn in_name(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

impl Lexer<'_> {
    fn push(&mut self, len: usize, word: Word) {
        self.words.push((self.at..self.at + len, word));
        self.at += len;
    }

    /// Whether an earlier look found that nothing closes `sign` here.
    fn is_unclosed(&self, sign: char) -> bool {
        let here = |(known, end): &(char, usize)| *known == sign && self.at < *end;
        self.unclosed.iter().any(here)
    }

    fn set_unclosed(&mut self, sign: char, end: usize) {
        self.unclosed.retain(|(known, _)| *known != sign);
        self.unclosed.push((sign, end));
    }

    /// Where the comment that starts here ends, after its `*/`.
    fn after_comment(&mut self) -> Option<usize> {
        let from = self.at + 2;
        let known = self
            .comment_end
            .filter(|end| end.is_none_or(|end| end >= from));
        let end = known.unwrap_or_else(|| {
            let inside = self.text.get(from..).unwrap_or_default();
            inside.find("*/").map(|at| from + at)
        });
        self.comment_end = Some(end);
        end.map(|end| end + 2)
    }

    fn line(&mut self) {
        let rest = self.text.get(self.at..).unwrap_or_default();
        let end = self.at + rest.find('\n').map_or(rest.len(), |at| at + 1);
        let blank = rest.len() - rest.trim_start_matches([' ', '\t']).len();
        let first = self.at + blank;
        let mut before = None;
        while let Some(c) = self
            .text
            .get(self.at..end)
            .and_then(|line| line.chars().next())
        {
            let start = self.at;
            if self.long(end, first) {
                return;
            }
            if self.at == start && !self.word(c, before, end) {
                self.at += c.len_utf8();
            }
            let passed = self.text.get(start..self.at).unwrap_or_default();
            before = passed.chars().next_back();
        }
    }

    /// Reads what may go on over the end of the line. Whether it did.
    fn long(&mut self, end: usize, first: usize) -> bool {
        let rest = self.text.get(self.at..).unwrap_or_default();
        let line = rest.get(..end - self.at).unwrap_or_default();
        if self.rules.blocks && line.starts_with("/*") {
            let len = self.after_comment().map(|after| after - self.at);
            match len {
                Some(len) if len <= line.len() => self.push(len, Word::Comment),
                // Only a comment that starts its line: a glob in a text, as
                // in `src/*`, is none.
                Some(len) if self.at == first => {
                    self.push(len, Word::Comment);
                    return true;
                }
                _ => self.at += 2,
            }
            return false;
        }
        let Some(quote) = self.rules.long_quote.filter(|q| line.starts_with(q)) else {
            return false;
        };
        if quote == "`" && !self.is_unclosed('`') {
            if self.template(line) {
                return false;
            }
            self.set_unclosed('`', end);
        }
        let inside = rest.get(quote.len()..).unwrap_or_default();
        match inside.find(quote) {
            Some(at) if at + 2 * quote.len() <= line.len() => {
                self.push(at + 2 * quote.len(), Word::Text);
                false
            }
            // Over several lines, or never closed: plain, and no guess at
            // what the words in it are.
            Some(at) => {
                self.at += at + 2 * quote.len();
                true
            }
            None => {
                self.at = end;
                true
            }
        }
    }

    /// A template that ends on its line, with what is in `${}` left plain.
    fn template(&mut self, line: &str) -> bool {
        let mut texts = Vec::new();
        let (mut from, mut depth, mut skip) = (0, 0usize, false);
        let mut previous = '\0';
        for (at, c) in line.char_indices().skip(1) {
            if skip {
                skip = false;
            } else if c == '\\' {
                skip = true;
            } else if depth > 0 {
                match c {
                    '{' => depth += 1,
                    '}' => depth -= 1,
                    _ => {}
                }
                if depth == 0 {
                    from = at + 1;
                }
            } else if c == '{' && previous == '$' {
                texts.push(from..at - 1);
                depth = 1;
            } else if c == '`' {
                texts.push(from..at + 1);
                let start = self.at;
                let texts = texts.into_iter().filter(|text| !text.is_empty());
                let words = texts.map(|text| (start + text.start..start + text.end, Word::Text));
                self.words.extend(words);
                self.at += at + 1;
                return true;
            }
            previous = c;
        }
        false
    }

    /// Reads one word that begins with `c`, after `before`. Whether it moved.
    fn word(&mut self, c: char, before: Option<char>, end: usize) -> bool {
        let line = self.text.get(self.at..end).unwrap_or_default();
        let line = line.trim_end_matches(['\n', '\r']);
        let named = before.is_some_and(in_name);
        if !self.rules.comment.is_empty() && line.starts_with(self.rules.comment) {
            // `https://` and `a#b` are no comments.
            let begins = match self.rules.comment {
                "#" => before.is_none_or(char::is_whitespace),
                _ => before != Some(':'),
            };
            if begins {
                self.push(line.len(), Word::Comment);
                return true;
            }
        }
        // The one in `don't` begins nothing.
        if self.rules.quotes.contains(c) && !(c == '\'' && named) {
            if self.is_unclosed(c) {
                return false;
            }
            let short = c == '\'' && self.rules.lifetimes;
            let Some(len) = quoted(line, c, short) else {
                if !short {
                    self.set_unclosed(c, end);
                }
                return false;
            };
            self.push(len, Word::Text);
            return true;
        }
        if named || !in_name(c) {
            return false;
        }
        let name: usize = line
            .chars()
            .take_while(|c| in_name(*c))
            .map(char::len_utf8)
            .sum();
        let word = line.get(..name).unwrap_or_default();
        if c.is_ascii_digit() {
            let fraction = line.get(name..).and_then(|rest| rest.strip_prefix('.'));
            let digits = fraction.map_or(0, |f| f.bytes().take_while(u8::is_ascii_digit).count());
            let len = if digits > 0 { name + 1 + digits } else { name };
            self.push(len, Word::Number);
        } else if self.rules.keywords.contains(&word) && before != Some('.') {
            self.push(name, Word::Keyword);
        } else {
            self.at += name;
        }
        true
    }
}

/// The longest character in quotes: `'\u{10ffff}'` and a little more.
const CHARACTER: usize = 16;

/// The length of the text in quotes at the start of `line`, if it ends there.
/// `short`: it holds one character, or else the sign began a lifetime.
fn quoted(line: &str, quote: char, short: bool) -> Option<usize> {
    let mut skip = false;
    let longest = if short { CHARACTER } else { usize::MAX };
    let end = line.char_indices().skip(1).take(longest).find(|(_, c)| {
        if skip {
            skip = false;
            return false;
        }
        skip = *c == '\\';
        *c == quote
    })?;
    let inside = line.get(1..end.0)?;
    // `&'a str, b: &'a` holds no character.
    let one = inside.starts_with('\\') || inside.chars().count() == 1;
    (!short || one).then_some(end.0 + 1)
}

#[cfg(test)]
#[path = "../syntax_tests.rs"]
mod tests;
