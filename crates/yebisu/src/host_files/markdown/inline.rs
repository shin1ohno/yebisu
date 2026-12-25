//! Emphasis, code spans and links in one run of text. Pairs are found with
//! tables made in one pass and a bounded stack, so hostile text of any shape
//! takes linear time and no recursion.
use crate::{host_files::text, terminal_links};
use std::{cell::Cell, collections::HashMap, ops::Range};

/// Open emphasis marks remembered; older ones stay as text.
const MAX_OPEN: usize = 32;
/// The longest link destination read.
const MAX_LINK: usize = 1024;
/// The most of a destination that is no web address drawn after its text.
const MAX_SHOWN: usize = 120;
/// Openings of a link without an end after which none is looked for: each
/// costs up to `MAX_LINK`.
const MAX_LOST: usize = 64;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Style {
    pub(crate) bold: bool,
    pub(crate) italic: bool,
    pub(crate) strike: bool,
    pub(crate) code: bool,
}

/// A stretch of `Inline::text` with one look; `link` indexes
/// `Inline::links`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub(crate) range: Range<usize>,
    pub(crate) style: Style,
    pub(crate) link: Option<usize>,
}

/// Text to draw, its looks in order without overlap, and the web addresses
/// its links open, each accepted by the terminal's own link rule.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Inline {
    pub(crate) text: String,
    pub(crate) spans: Vec<Span>,
    pub(crate) links: Vec<String>,
}

enum Token<'a> {
    Text(&'a str),
    Char(char),
    Code(&'a str),
    /// A run of one emphasis character.
    Mark {
        run: &'a str,
        opens: bool,
        closes: bool,
    },
    Link(&'a str),
    LinkEnd(&'a str),
}

/// For each run of backticks, where the next run of the same length is.
fn code_ends(source: &str) -> HashMap<usize, usize> {
    let mut runs = Vec::new();
    let bytes = source.as_bytes();
    let mut at = 0;
    while at < bytes.len() {
        let length = bytes[at..].iter().take_while(|byte| **byte == b'`').count();
        if length > 0 {
            runs.push((at, length));
        }
        at += length.max(1);
    }
    let mut next = HashMap::new();
    let mut ends = HashMap::new();
    for (at, length) in runs.into_iter().rev() {
        if let Some(end) = next.insert(length, at) {
            ends.insert(at, end);
        }
    }
    ends
}

/// The `]` of each `[` that is followed by `(`, outside the spans of `code`.
fn brackets(source: &str, code: &HashMap<usize, usize>) -> HashMap<usize, usize> {
    let bytes = source.as_bytes();
    let (mut open, mut pairs) = (Vec::new(), HashMap::new());
    let mut at = 0;
    while at < bytes.len() {
        match bytes[at] {
            b'\\' => at += 1,
            b'`' => {
                let run = bytes[at..].iter().take_while(|byte| **byte == b'`').count();
                at = code.get(&at).unwrap_or(&at) + run;
                continue;
            }
            b'[' => open.push(at),
            b']' => {
                if let Some(start) = open.pop()
                    && bytes.get(at + 1) == Some(&b'(')
                {
                    pairs.insert(start, at);
                }
            }
            _ => {}
        }
        at += 1;
    }
    pairs
}

/// The destination after `](`, without a title, and the bytes to skip past
/// its `)`.
fn destination(rest: &str) -> Option<(&str, usize)> {
    let mut depth = 0_usize;
    let mut end = None;
    for (at, ch) in rest.char_indices() {
        if at > MAX_LINK {
            return None;
        }
        match ch {
            '(' => depth += 1,
            ')' if depth == 0 => {
                let whole = rest[..end.unwrap_or(at)].trim();
                let bare = whole.strip_prefix('<').and_then(|w| w.strip_suffix('>'));
                return Some((bare.unwrap_or(whole), at + 1));
            }
            ')' => depth -= 1,
            // What follows a blank is the title.
            ch if ch.is_whitespace() && at > 0 && end.is_none() => end = Some(at),
            _ => {}
        }
    }
    None
}

const ENTITIES: [(&str, char); 6] = [
    ("&amp;", '&'),
    ("&lt;", '<'),
    ("&gt;", '>'),
    ("&quot;", '"'),
    ("&#39;", '\''),
    ("&nbsp;", ' '),
];

/// The tokens at `at`, where a mark stands, and the bytes they cover; none
/// for a mark that is only text.
fn mark<'a>(
    source: &'a str,
    at: usize,
    previous: char,
    found: &Found<'a>,
) -> (Vec<Token<'a>>, usize) {
    let rest = &source[at..];
    let Some(ch) = rest.chars().next() else {
        return (Vec::new(), 1);
    };
    match ch {
        '\\' => match rest[1..].chars().next() {
            Some(next) if next.is_ascii_punctuation() => (vec![Token::Char(next)], 2),
            _ => (Vec::new(), 1),
        },
        '`' => {
            let run = rest.len() - rest.trim_start_matches('`').len();
            match found.code.get(&at) {
                Some(end) => {
                    let code = Token::Code(source[at + run..*end].trim());
                    (vec![code], end + run - at)
                }
                None => (Vec::new(), run),
            }
        }
        '&' => match ENTITIES.iter().find(|(name, _)| rest.starts_with(name)) {
            Some((name, ch)) => (vec![Token::Char(*ch)], name.len()),
            None => (Vec::new(), 1),
        },
        // A picture is never fetched: its text stands for it.
        '!' => {
            let end = found.brackets.get(&(at + 1));
            match end.and_then(|end| Some((*end, found.destination(source, *end)?.1))) {
                Some((end, skip)) => (
                    vec![
                        Token::Text("[image: "),
                        Token::Text(&source[at + 2..end]),
                        Token::Text("]"),
                    ],
                    end + 2 + skip - at,
                ),
                None => (Vec::new(), 1),
            }
        }
        '*' | '_' | '~' => {
            let run = rest.len() - rest.trim_start_matches(ch).len();
            let after = rest[run..].chars().next().unwrap_or(' ');
            // A mark inside a word, as in `snake_case`, is text.
            let inside = ch != '*' && previous.is_alphanumeric() && after.is_alphanumeric();
            let fits = if ch == '~' { run == 2 } else { run <= 3 };
            if inside || !fits {
                return (Vec::new(), run);
            }
            let mark = Token::Mark {
                run: &rest[..run],
                opens: !after.is_whitespace(),
                closes: !previous.is_whitespace(),
            };
            (vec![mark], run)
        }
        ch => (Vec::new(), ch.len_utf8()),
    }
}

/// What one pass over the text found.
struct Found<'a> {
    code: HashMap<usize, usize>,
    brackets: HashMap<usize, usize>,
    /// The link being read: where its `]` is, its destination, and the bytes
    /// from there to its `)`.
    link: Option<(usize, &'a str, usize)>,
    /// Openings of a link that had no end.
    lost: Cell<usize>,
}

impl<'a> Found<'a> {
    /// The destination after the `]` at `end`.
    fn destination(&self, source: &'a str, end: usize) -> Option<(&'a str, usize)> {
        if self.lost.get() >= MAX_LOST {
            return None;
        }
        let found = destination(&source[end + 2..]);
        self.lost
            .set(self.lost.get() + usize::from(found.is_none()));
        found
    }
}

fn tokens(source: &str) -> Vec<Token<'_>> {
    let code = code_ends(source);
    let mut found = Found {
        brackets: brackets(source, &code),
        code,
        link: None,
        lost: Cell::new(0),
    };
    let mut tokens = Vec::new();
    let (mut at, mut plain) = (0, 0);
    let mut previous = ' ';
    while at < source.len() {
        let rest = &source[at..];
        let (new, taken) = if let Some((end, target, taken)) = found.link
            && end <= at
        {
            found.link = None;
            // Something in the link may have taken its end: it ends here.
            let taken = if end == at { taken } else { 0 };
            (vec![Token::LinkEnd(target)], taken)
        } else if rest.starts_with('[') && found.link.is_none() {
            let end = found.brackets.get(&at);
            match end.and_then(|end| Some((*end, found.destination(source, *end)?))) {
                Some((end, (target, skip))) => {
                    found.link = Some((end, target, skip + 2));
                    (vec![Token::Link(target)], 1)
                }
                None => (Vec::new(), 1),
            }
        } else if found.link.is_none()
            && !previous.is_alphanumeric()
            && let Some(length) = terminal_links::web_token(head(rest)).map(str::len)
        {
            let url = &rest[..length];
            (
                vec![Token::Link(url), Token::Text(url), Token::LinkEnd(url)],
                length,
            )
        } else {
            mark(source, at, previous, &found)
        };
        if !new.is_empty() {
            tokens.push(Token::Text(&source[plain..at]));
            tokens.extend(new);
            plain = at + taken;
        }
        at += taken;
        previous = source[..at].chars().next_back().unwrap_or(' ');
    }
    tokens.push(Token::Text(&source[plain..]));
    tokens
}

/// At most `MAX_LINK` bytes of `text`.
fn head(text: &str) -> &str {
    let mut end = text.len().min(MAX_LINK);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    &text[..end]
}

/// For each token that is a mark, whether it opens (`true`) or closes a
/// pair; a mark without a pair is absent and stays text.
fn paired(tokens: &[Token<'_>]) -> HashMap<usize, bool> {
    let mut open: Vec<(usize, &str)> = Vec::new();
    let mut roles = HashMap::new();
    for (index, token) in tokens.iter().enumerate() {
        let Token::Mark { run, opens, closes } = token else {
            continue;
        };
        if *closes && let Some(at) = open.iter().rposition(|(_, other)| other == run) {
            roles.insert(open[at].0, true);
            roles.insert(index, false);
            open.truncate(at);
        } else if *opens && open.len() < MAX_OPEN {
            open.push((index, run));
        }
    }
    roles
}

impl Inline {
    fn push(&mut self, text: &str, style: Style, link: Option<usize>) {
        if text.is_empty() {
            return;
        }
        let start = self.text.len();
        self.text.push_str(text);
        if style == Style::default() && link.is_none() {
            return;
        }
        let end = self.text.len();
        match self.spans.last_mut() {
            Some(last) if last.range.end == start && last.style == style && last.link == link => {
                last.range.end = end;
            }
            _ => self.spans.push(Span {
                range: start..end,
                style,
                link,
            }),
        }
    }
}

pub(super) fn parse(source: &str) -> Inline {
    let tokens = tokens(source);
    let roles = paired(&tokens);
    let mut out = Inline::default();
    let mut style = Style::default();
    let mut link = None;
    let mut link_start = 0;
    for (index, token) in tokens.iter().enumerate() {
        match token {
            Token::Text(text) => out.push(text, style, link),
            Token::Char(ch) => out.push(ch.encode_utf8(&mut [0; 4]), style, link),
            Token::Code(code) => out.push(
                code,
                Style {
                    code: true,
                    ..style
                },
                link,
            ),
            Token::Mark { run, .. } => match roles.get(&index) {
                None => out.push(run, style, link),
                Some(on) if run.starts_with('~') => style.strike = *on,
                Some(on) => {
                    style.italic = if run.len() != 2 { *on } else { style.italic };
                    style.bold = if run.len() != 1 { *on } else { style.bold };
                }
            },
            Token::Link(target) => {
                link_start = out.text.len();
                link = terminal_links::web_address(target).map(|url| {
                    out.links.push(url);
                    out.links.len() - 1
                });
            }
            // A destination that is no web address opens nothing here: it is
            // drawn after its text. One without text is its own text.
            Token::LinkEnd(target) => {
                let shown = text::line(target, MAX_SHOWN);
                if out.text.len() == link_start {
                    out.push(&shown, style, link);
                } else if link.is_none() && !target.is_empty() && !target.starts_with('#') {
                    out.push(&format!(" ({shown})"), style, None);
                }
                link = None;
            }
        }
    }
    out
}
