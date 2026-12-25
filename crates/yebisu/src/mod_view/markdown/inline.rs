//! The styles, links and images inside one block. One pass over the source:
//! signs are written out as text and cut when their other half is found, so
//! what does not close is drawn as it was typed.
use super::{
    Budget, Options, Piece, html,
    rich::{Rich, Style},
};
use crate::terminal_links;
use std::collections::BTreeSet;

/// Open brackets and style signs remembered; an older one stays text.
const BRACKETS: usize = 32;
const SIGNS: usize = 64;
/// The longest address read.
const ADDRESS: usize = 2_048;

pub(super) fn read(source: &str, options: Options, budget: &mut Budget) -> Piece {
    let mut reader = Reader {
        source,
        at: 0,
        options,
        rich: Rich::default(),
        brackets: Vec::new(),
        signs: Vec::new(),
        unclosed: BTreeSet::new(),
    };
    while reader.step() {}
    // Tags and comments leave their blanks behind.
    reader.rich.trim_spaces();
    let out = &reader.rich.out;
    let blank = out.len() - out.trim_start_matches(' ').len();
    reader.rich.cut.push(0..blank);
    reader.rich.finish(budget)
}

struct Bracket {
    /// Where the bracket is in the text, and where what it holds starts.
    out: usize,
    inside: usize,
    image: bool,
    /// The styles before it.
    styles: usize,
}

/// A run of `*`, `_` or `~~` that may open a style.
struct Sign {
    sign: char,
    out: usize,
    count: usize,
}

struct Reader<'a> {
    source: &'a str,
    at: usize,
    options: Options,
    rich: Rich,
    brackets: Vec<Bracket>,
    signs: Vec<Sign>,
    /// The lengths of backtick runs that nothing closes.
    unclosed: BTreeSet<usize>,
}

impl<'a> Reader<'a> {
    fn rest(&self) -> &'a str {
        self.source.get(self.at..).unwrap_or_default()
    }

    /// Writes `count` bytes as they are.
    fn keep(&mut self, count: usize) {
        let words = self.rest().get(..count).unwrap_or_default();
        self.rich.out.push_str(words);
        self.at += count;
    }

    fn step(&mut self) -> bool {
        let rest = self.rest();
        let Some(first) = rest.chars().next() else {
            return false;
        };
        match first {
            '\\' => self.escape(),
            '`' => self.code(),
            '\n' => self.line_end(),
            '&' => match html::entity(rest) {
                Some((c, len)) => {
                    self.rich.out.push(c);
                    self.at += len;
                }
                None => self.keep(1),
            },
            '<' => self.angle(),
            '!' if rest.starts_with("![") => self.open(true),
            '[' => self.open(false),
            ']' => self.close(),
            '*' | '_' | '~' => self.sign(first),
            'h' if self.starts_word() && terminal_links::web_token(rest).is_some() => self.bare(),
            _ => {
                let plain = |c: char| {
                    !matches!(
                        c,
                        '\\' | '`' | '\n' | '&' | '<' | '!' | '[' | ']' | '*' | '_' | '~' | 'h'
                    )
                };
                let more = rest.chars().skip(1).take_while(|c| plain(*c));
                self.keep(first.len_utf8() + more.map(char::len_utf8).sum::<usize>());
            }
        }
        true
    }

    fn starts_word(&self) -> bool {
        let before = self.source.get(..self.at).unwrap_or_default();
        !before
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric)
    }

    fn escape(&mut self) {
        match self.rest().chars().nth(1) {
            Some('\n') => {
                self.at += 1;
                self.break_line();
            }
            Some(c) if c.is_ascii_punctuation() => {
                self.at += 1;
                self.keep(1);
            }
            _ => self.keep(1),
        }
    }

    /// A line break of the source is a space, or a break after two spaces.
    fn line_end(&mut self) {
        if self.rich.out.ends_with("  ") {
            self.break_line();
        } else {
            self.trim_line();
            self.rich.out.push(' ');
        }
    }

    fn break_line(&mut self) {
        self.trim_line();
        self.rich.out.push('\n');
    }

    fn trim_line(&mut self) {
        self.rich.trim_spaces();
        let rest = self.rest();
        self.at += rest.len() - rest.trim_start_matches(['\n', ' ']).len();
    }

    fn code(&mut self) {
        let rest = self.rest();
        let ticks = rest.len() - rest.trim_start_matches('`').len();
        let body = rest.get(ticks..).unwrap_or_default();
        let end = (!self.unclosed.contains(&ticks))
            .then(|| run_of(body, ticks))
            .flatten();
        let Some(inside) = end.and_then(|end| body.get(..end)) else {
            self.unclosed.insert(ticks);
            self.keep(ticks);
            return;
        };
        self.at += 2 * ticks + inside.len();
        let words = inside.replace('\n', " ");
        // One space on each side sets a backtick apart from the signs.
        let bare = words.strip_prefix(' ').and_then(|w| w.strip_suffix(' '));
        let words = bare.filter(|w| !w.trim().is_empty()).unwrap_or(&words);
        let from = self.rich.out.len();
        self.rich.out.push_str(words);
        self.rich.style(from, Style::Code);
    }

    fn angle(&mut self) {
        let rest = self.rest();
        let address = head(rest, ADDRESS)
            .strip_prefix('<')
            .and_then(|inside| inside.split_once('>'))
            .and_then(|(address, _)| terminal_links::web_address(address));
        if let Some(url) = address {
            let len = url.len() + 2;
            let (from, inner) = (self.rich.out.len(), self.rich.styles.len());
            self.rich.out.push_str(&url);
            self.rich.link(from, inner, url);
            self.at += len;
            return;
        }
        if !self.options.raw_html {
            self.keep(1);
            return;
        }
        match html::markup(rest) {
            Some(html::Markup::Comment { len }) => self.at += len,
            Some(html::Markup::Tag(tag)) if tag.is("br") => {
                self.at += tag.len;
                self.break_line();
            }
            Some(html::Markup::Tag(tag)) if tag.is("img") => {
                self.at += tag.len;
                let from = self.rich.out.len();
                self.rich
                    .out
                    .push_str(&tag.attribute("alt").unwrap_or_default());
                let source = tag.attribute("src").unwrap_or_default();
                self.rich.image(from, &source);
            }
            // The words between known tags are kept, the tags are not. Any
            // other `<` is what someone typed, such as `Vec<String>`.
            Some(html::Markup::Tag(tag)) if tag.known() => self.at += tag.len,
            _ => self.keep(1),
        }
    }

    fn open(&mut self, image: bool) {
        let out = self.rich.out.len();
        self.keep(if image { 2 } else { 1 });
        if self.brackets.len() < BRACKETS {
            self.brackets.push(Bracket {
                out,
                inside: self.rich.out.len(),
                image,
                styles: self.rich.styles.len(),
            });
        }
    }

    fn close(&mut self) {
        let Some(bracket) = self.brackets.pop() else {
            self.keep(1);
            return;
        };
        let after = self.rest().get(1..).unwrap_or_default();
        let Some((address, len)) = target(after) else {
            self.keep(1);
            return;
        };
        self.rich.cut.push(bracket.out..bracket.inside);
        self.at += 1 + len;
        if bracket.image {
            self.rich.image(bracket.inside, address);
        } else if let Some(url) = terminal_links::web_address(address) {
            self.rich.link(bracket.inside, bracket.styles, url);
        }
    }

    fn sign(&mut self, sign: char) {
        let rest = self.rest();
        let mut count = rest.len() - rest.trim_start_matches(sign).len();
        let word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let blank = |c: Option<char>| c.is_none_or(char::is_whitespace);
        let before = self.source.get(..self.at).unwrap_or_default();
        let (before, after) = (before.chars().next_back(), rest.chars().nth(count));
        let mut out = self.rich.out.len();
        self.keep(count);
        if sign == '~' && count != 2 {
            return;
        }
        // `snake_case_names` are no styles.
        let inside_word = sign == '_' && word(before) && word(after);
        if !blank(before) && !inside_word {
            while count > 0 {
                let Some(at) = self.signs.iter().rposition(|open| open.sign == sign) else {
                    break;
                };
                let Some(open) = self.signs.get_mut(at) else {
                    break;
                };
                let used = if open.count >= 2 && count >= 2 { 2 } else { 1 };
                open.count -= used;
                let start = open.out + open.count;
                let spent = open.count == 0;
                // An empty style is two signs, not a style.
                if start + used == out {
                    open.count += used;
                    break;
                }
                self.signs.truncate(if spent { at } else { at + 1 });
                let style = match (sign, used) {
                    ('~', _) => Style::Strike,
                    (_, 2) => Style::Bold,
                    _ => Style::Italic,
                };
                self.rich.styles.push((start + used..out, style));
                self.rich.cut.push(start..start + used);
                self.rich.cut.push(out..out + used);
                out += used;
                count -= used;
            }
        }
        if count > 0 && !blank(after) && !inside_word {
            if self.signs.len() == SIGNS {
                self.signs.remove(0);
            }
            self.signs.push(Sign { sign, out, count });
        }
    }

    fn bare(&mut self) {
        let Some(url) = terminal_links::web_token(self.rest()) else {
            self.keep(1);
            return;
        };
        let (from, inner) = (self.rich.out.len(), self.rich.styles.len());
        self.keep(url.len());
        self.rich.link(from, inner, url.to_owned());
    }
}

/// At most `limit` bytes of `text`: what follows a sign is read again for the
/// next sign, so it has to be short.
fn head(text: &str, limit: usize) -> &str {
    text.get(..text.floor_char_boundary(limit))
        .unwrap_or_default()
}

/// Where a run of exactly `count` backticks starts in `text`.
fn run_of(text: &str, count: usize) -> Option<usize> {
    let mut at = 0;
    while let Some(found) = text.get(at..)?.find('`') {
        let start = at + found;
        let run = text.get(start..)?;
        let len = run.len() - run.trim_start_matches('`').len();
        if len == count {
            return Some(start);
        }
        at = start + len;
    }
    None
}

/// The address in `(address "title")` at the start of `text`, and the length
/// of all of it.
fn target(text: &str) -> Option<(&str, usize)> {
    let text = head(text, 2 * ADDRESS);
    let inside = text.strip_prefix('(')?.trim_start();
    let (address, rest) = if let Some(inside) = inside.strip_prefix('<') {
        let end = inside.find(['<', '>', '\n'])?;
        let (address, rest) = inside.split_at_checked(end)?;
        (address, rest.strip_prefix('>')?)
    } else {
        let mut depth = 0usize;
        let end = inside
            .char_indices()
            .find(|(_, c)| {
                match c {
                    '(' => depth += 1,
                    ')' if depth == 0 => return true,
                    ')' => depth -= 1,
                    c => return c.is_whitespace(),
                }
                false
            })?
            .0;
        inside.split_at_checked(end)?
    };
    let rest = rest.trim_start();
    let rest = match rest.chars().next()? {
        quote @ ('"' | '\'') => {
            let title = rest.get(1..)?;
            let end = title.bytes().position(|b| b == quote as u8)?;
            title.get(end + 1..)?.trim_start()
        }
        _ => rest,
    };
    let rest = rest.strip_prefix(')')?;
    Some((address, text.len() - rest.len()))
}
