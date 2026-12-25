//! HTML as text. No page is built and nothing is loaded: known tags are left
//! out, breaks and list items kept, an image is its words.
use super::{
    Body, Place, Writer,
    rich::{Rich, Style},
};

/// The longest tag, comment or entity read.
const TAG: usize = 4_096;
const ENTITY: usize = 10;
/// Styles remembered until their end tag.
const OPEN: usize = 64;

/// Tags left out of drawn text. What is not here stays: `Vec<String>` is no
/// markup.
const KNOWN: &[&str] = &[
    // keep-sorted start
    "a",
    "b",
    "blockquote",
    "body",
    "br",
    "center",
    "code",
    "dd",
    "del",
    "details",
    "div",
    "dl",
    "dt",
    "em",
    "font",
    "h1",
    "h2",
    "h3",
    "h4",
    "h5",
    "h6",
    "head",
    "hr",
    "html",
    "i",
    "img",
    "ins",
    "kbd",
    "li",
    "mark",
    "ol",
    "p",
    "picture",
    "pre",
    "s",
    "section",
    "small",
    "source",
    "span",
    "strong",
    "sub",
    "summary",
    "sup",
    "table",
    "tbody",
    "td",
    "th",
    "thead",
    "tr",
    "u",
    "ul",
    // keep-sorted end
];

/// Tags that stay on the line they are in.
const INLINE: &[&str] = &[
    // keep-sorted start
    "a", "b", "code", "del", "em", "font", "i", "img", "ins", "kbd", "mark", "picture", "s",
    "small", "source", "span", "strong", "sub", "sup", "td", "th", "u",
    // keep-sorted end
];

pub(super) enum Markup<'a> {
    Tag(Tag<'a>),
    Comment { len: usize },
}

pub(super) struct Tag<'a> {
    name: &'a str,
    closing: bool,
    attributes: &'a str,
    pub(super) len: usize,
}

impl Tag<'_> {
    pub(super) fn is(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name)
    }

    fn among(&self, names: &[&str]) -> bool {
        names.iter().any(|name| self.is(name))
    }

    pub(super) fn known(&self) -> bool {
        self.among(KNOWN)
    }

    /// The value of attribute `name`, with its entities read.
    pub(super) fn attribute(&self, name: &str) -> Option<String> {
        let mut rest = self.attributes;
        loop {
            rest = rest.trim_start_matches(|c: char| c.is_whitespace() || c == '/');
            let end = rest.find(|c: char| c.is_whitespace() || c == '=')?;
            let (found, after) = rest.split_at_checked(end)?;
            let after = after.trim_start();
            let Some(value) = after.strip_prefix('=') else {
                rest = after;
                continue;
            };
            let value = value.trim_start();
            let (value, after) = match value.chars().next()? {
                quote @ ('"' | '\'') => value.get(1..)?.split_once(quote)?,
                _ => value.split_once(char::is_whitespace).unwrap_or((value, "")),
            };
            if found.eq_ignore_ascii_case(name) {
                return Some(words(value));
            }
            rest = after;
        }
    }
}

/// The tag or comment `text` starts with.
pub(super) fn markup(text: &str) -> Option<Markup<'_>> {
    let text = text.get(..text.floor_char_boundary(TAG))?;
    if let Some(comment) = text.strip_prefix("<!--") {
        let len = comment.find("-->")? + "<!---->".len();
        return Some(Markup::Comment { len });
    }
    let inside = text.strip_prefix('<')?;
    let (closing, inside) = match inside.strip_prefix('/') {
        Some(inside) => (true, inside),
        None => (false, inside),
    };
    let name = inside
        .split(|c: char| !c.is_ascii_alphanumeric())
        .next()
        .filter(|name| name.starts_with(|c: char| c.is_ascii_alphabetic()))?;
    let attributes = inside.get(name.len()..)?;
    let mut quote = None;
    let end = attributes.char_indices().find_map(|(at, c)| match quote {
        Some(open) => {
            if c == open {
                quote = None;
            }
            None
        }
        None => match c {
            '"' | '\'' => {
                quote = Some(c);
                None
            }
            '<' | '>' => Some((at, c)),
            _ => None,
        },
    })?;
    // An address in angle brackets, `<http://…>`, is no tag.
    let (end, _) = Some(end).filter(|(_, c)| *c == '>' && !attributes.starts_with(':'))?;
    Some(Markup::Tag(Tag {
        name,
        closing,
        attributes: attributes.get(..end)?,
        len: text.len() - attributes.len() + end + 1,
    }))
}

/// The character an entity at the start of `text`, after `before`, names, and
/// its length. One that would not be seen stays as it was typed.
pub(super) fn entity(text: &str, before: Option<char>) -> Option<(char, usize)> {
    let head = text.get(..text.floor_char_boundary(ENTITY))?;
    let (name, _) = head.strip_prefix('&')?.split_once(';')?;
    let c = match name {
        "amp" => '&',
        "lt" => '<',
        "gt" => '>',
        "quot" => '"',
        "apos" => '\'',
        "nbsp" => '\u{a0}',
        "copy" => '©',
        "hellip" => '…',
        "mdash" => '—',
        "ndash" => '–',
        "middot" => '·',
        _ => {
            let number = name.strip_prefix('#')?;
            let code = match number.strip_prefix(['x', 'X']) {
                Some(hex) => u32::from_str_radix(hex, 16).ok()?,
                None => number.parse().ok()?,
            };
            // A carriage return would not be seen either.
            char::from_u32(code).filter(|c| *c != '\r' && !super::hidden::hides(*c, before))?
        }
    };
    Some((c, name.len() + 2))
}

/// `text` with its entities read.
fn words(text: &str) -> String {
    let mut words = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = rest.find('&') {
        let (before, after) = rest.split_at(at);
        words.push_str(before);
        let (c, len) = entity(after, words.chars().next_back()).unwrap_or(('&', 1));
        words.push(c);
        rest = after.get(len..).unwrap_or_default();
    }
    words.push_str(rest);
    words
}

/// Reads a whole HTML text as paragraphs, headings, list items and code.
pub(super) fn read(source: &str, writer: &mut Writer<'_>) {
    let mut page = Page {
        writer,
        rich: Rich::default(),
        open: Vec::new(),
        place: Place::default(),
        level: 0,
        literal: false,
    };
    let mut rest = source;
    while !rest.is_empty() {
        if !page.writer.fits(6) {
            page.flush();
            page.writer.rest(rest);
            return;
        }
        let len = match markup(rest) {
            Some(Markup::Comment { len }) => len,
            Some(Markup::Tag(tag)) if tag.among(&["script", "style", "title"]) => {
                // Their content is no text of the page.
                let end = format!("</{}", tag.name);
                let after = rest.get(tag.len..).unwrap_or_default();
                tag.len
                    + if tag.closing {
                        0
                    } else {
                        after.find(&end).unwrap_or(after.len())
                    }
            }
            Some(Markup::Tag(tag)) => {
                page.tag(&tag);
                tag.len
            }
            None => {
                let first = rest.chars().next().map_or(1, char::len_utf8);
                let more = rest.get(first..).unwrap_or_default();
                let len = first + more.find('<').unwrap_or(more.len());
                page.words(&words(rest.get(..len).unwrap_or_default()));
                len
            }
        };
        rest = rest.get(len..).unwrap_or_default();
    }
    page.flush();
}

struct Page<'a, 'b> {
    writer: &'a mut Writer<'b>,
    rich: Rich,
    /// Start tags with a style, and where their text starts.
    open: Vec<(String, usize, Style)>,
    place: Place,
    /// The heading level, 0 outside one.
    level: u8,
    /// Inside `pre`: blanks and line breaks are kept.
    literal: bool,
}

impl Page<'_, '_> {
    fn words(&mut self, words: &str) {
        if self.literal {
            self.rich.out.push_str(words);
            return;
        }
        for (at, word) in words.split([' ', '\n', '\t', '\r']).enumerate() {
            let out = &mut self.rich.out;
            if at > 0 && !out.is_empty() && !out.ends_with([' ', '\n']) {
                out.push(' ');
            }
            out.push_str(word);
        }
    }

    fn tag(&mut self, tag: &Tag<'_>) {
        if tag.is("img") {
            let from = self.rich.out.len();
            self.words(&tag.attribute("alt").unwrap_or_default());
            self.rich
                .image(from, &tag.attribute("src").unwrap_or_default());
        } else if tag.is("br") {
            self.rich.trim_spaces();
            self.rich.out.push('\n');
        } else if tag.closing && tag.among(INLINE) {
            self.end(tag);
        } else if tag.among(INLINE) {
            self.start(tag);
        } else {
            self.flush();
            self.block(tag);
        }
    }

    fn start(&mut self, tag: &Tag<'_>) {
        let style = if tag.among(&["b", "strong", "th"]) {
            Style::Bold
        } else if tag.among(&["i", "em"]) {
            Style::Italic
        } else if tag.among(&["s", "del"]) {
            Style::Strike
        } else if tag.among(&["code", "kbd"]) && !self.literal {
            Style::Code
        } else if let Some(url) = tag
            .attribute("href")
            .and_then(|url| super::web_address(&url))
        {
            self.rich.links.push(url);
            Style::Link(self.rich.links.len() - 1)
        } else {
            return;
        };
        if self.open.len() < OPEN {
            let name = tag.name.to_ascii_lowercase();
            self.open.push((name, self.rich.out.len(), style));
        }
    }

    fn end(&mut self, tag: &Tag<'_>) {
        if let Some(at) = self.open.iter().rposition(|(name, ..)| tag.is(name)) {
            let (_, from, style) = self.open.remove(at);
            self.rich.style(from, style);
        }
        // Cells of a row stand apart.
        if tag.among(&["td", "th"]) {
            self.words(" ");
        }
    }

    fn block(&mut self, tag: &Tag<'_>) {
        let level = tag.name.get(1..).and_then(|n| n.parse::<u8>().ok());
        let heading = level.filter(|level| {
            (1..=6).contains(level) && tag.name.starts_with(['h', 'H']) && !tag.closing
        });
        self.level = heading.unwrap_or(0);
        if tag.is("pre") {
            self.literal = !tag.closing;
        } else if tag.is("hr") {
            self.writer.block(Place::default(), Body::Rule);
        } else if tag.is("li") {
            self.place.marker = (!tag.closing).then(|| "•".into());
        } else if tag.among(&["ul", "ol"]) {
            self.place.indent = deeper(self.place.indent, tag.closing);
        } else if tag.is("blockquote") {
            self.place.quote = deeper(self.place.quote, tag.closing);
        }
    }

    fn flush(&mut self) {
        for (_, from, style) in self.open.drain(..) {
            self.rich.style(from, style);
        }
        let mut rich = std::mem::take(&mut self.rich);
        rich.trim_spaces();
        if rich.out.trim().is_empty() {
            return;
        }
        let place = self.place.clone();
        self.place.marker = None;
        if self.literal {
            self.writer.code(place, "", rich.out.trim_matches('\n'));
            return;
        }
        let piece = rich.finish(self.writer.budget);
        let piece = self.writer.piece(piece);
        let body = match self.level {
            0 => Body::Text(piece),
            level => Body::Heading { level, piece },
        };
        self.writer.block(place, body);
    }
}

fn deeper(depth: u8, closing: bool) -> u8 {
    if closing {
        depth.saturating_sub(1)
    } else {
        (depth + 1).min(super::blocks::DEPTH)
    }
}
