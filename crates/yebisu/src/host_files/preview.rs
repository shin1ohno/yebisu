//! What a file is, told from its bytes, and what the sheet draws of it.
//! Built on the reader's thread: the UI only draws.
use super::{
    language::Language,
    lexer::{Colours, Lexer},
    markdown::{self, Document},
    picture::{Picture, Refused},
    text,
};
use std::sync::Arc;

/// Bytes shown as text; the rest of a longer file is left out.
const MAX_TEXT: usize = 1024 * 1024;
const MAX_LINES: usize = 50_000;
/// Characters of one line drawn.
const MAX_LINE: usize = 2000;

const MARKDOWN: [&str; 4] = ["markdown", "md", "mdown", "mkd"];

/// Whether `name` ends as Markdown files do.
pub(crate) fn is_markdown(name: &str) -> bool {
    let name = name.rsplit('/').next().unwrap_or(name);
    name.rsplit_once('.').is_some_and(|(stem, extension)| {
        !stem.is_empty() && MARKDOWN.contains(&extension.to_ascii_lowercase().as_str())
    })
}

/// The lines of a text file, safe to draw.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Source {
    /// The lines as the file has them, for a copy.
    pub(crate) raw: Vec<String>,
    pub(crate) lines: Vec<String>,
    /// Each line's colours.
    pub(crate) colours: Vec<Colours>,
    /// The file has more than is shown.
    pub(crate) cut: bool,
}

#[derive(Clone, Debug)]
pub(crate) enum Preview {
    Markdown {
        document: Arc<Document>,
        source: Arc<Source>,
    },
    Text(Arc<Source>),
    Picture(Picture),
    /// A picture that is not drawn, and why.
    NoPicture(Refused),
    /// A PDF, which this app cannot draw yet: its size.
    Pdf(usize),
    /// No preview: its size.
    Binary(usize),
}

impl Preview {
    /// The preview of a file called `name`. The bytes tell what it is; the
    /// name only tells Markdown from other text.
    pub(crate) fn build(name: &str, bytes: &[u8]) -> Self {
        match Picture::read(bytes) {
            Some(Ok(picture)) => return Self::Picture(picture),
            Some(Err(refused)) => return Self::NoPicture(refused),
            None => {}
        }
        if is_pdf(bytes) {
            return Self::Pdf(bytes.len());
        }
        let Some((text, cut)) = decode(bytes) else {
            return Self::Binary(bytes.len());
        };
        let mut source = source(&text, Language::for_name(name));
        source.cut |= cut;
        let source = Arc::new(source);
        if is_markdown(name) {
            let mut document = markdown::parse(&text);
            document.cut |= source.cut;
            return Self::Markdown {
                document: Arc::new(document),
                source,
            };
        }
        Self::Text(source)
    }
}

/// Readers accept a PDF's mark anywhere in its first kilobyte.
fn is_pdf(bytes: &[u8]) -> bool {
    let head = &bytes[..bytes.len().min(1024)];
    head.starts_with(b"%PDF-")
        || (head.contains(&0) || std::str::from_utf8(head).is_err())
            && head.windows(5).any(|part| part == b"%PDF-")
}

fn source(text: &str, language: Language) -> Source {
    let mut rest = text.lines();
    let raw: Vec<_> = rest.by_ref().take(MAX_LINES).map(str::to_owned).collect();
    let lines: Vec<_> = raw.iter().map(|line| text::line(line, MAX_LINE)).collect();
    let mut lexer = Lexer::new(language);
    Source {
        colours: lines.iter().map(|line| lexer.line(line)).collect(),
        lines,
        raw,
        cut: rest.next().is_some(),
    }
}

/// `bytes` as text and whether it was cut, or `None` for anything else.
pub(super) fn decode(bytes: &[u8]) -> Option<(String, bool)> {
    let cut = bytes.len() > MAX_TEXT;
    let bytes = &bytes[..bytes.len().min(MAX_TEXT)];
    let wide = match bytes {
        [0xff, 0xfe, rest @ ..] => Some((rest, u16::from_le_bytes as fn([u8; 2]) -> u16)),
        [0xfe, 0xff, rest @ ..] => Some((rest, u16::from_be_bytes as fn([u8; 2]) -> u16)),
        _ => None,
    };
    let text = match wide {
        Some((rest, unit)) => {
            let units = rest.as_chunks::<2>().0.iter().map(|pair| unit(*pair));
            char::decode_utf16(units)
                .map(|ch| ch.unwrap_or(char::REPLACEMENT_CHARACTER))
                .collect()
        }
        None => String::from_utf8_lossy(bytes).into_owned(),
    };
    // Text has no such controls, and at most a few bytes of another encoding.
    let odd = |ch: &char| {
        ch.is_control() && !matches!(ch, '\n' | '\r' | '\t' | '\u{b}' | '\u{c}' | '\u{1b}')
    };
    let wrong = text.matches(char::REPLACEMENT_CHARACTER).count();
    let readable = !text.chars().any(|ch| odd(&ch)) && wrong * 20 <= text.len();
    readable.then_some((text, cut))
}

#[cfg(test)]
#[path = "preview_tests.rs"]
mod tests;
