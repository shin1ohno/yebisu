//! Finds the last thing that a message in Markdown says, without what it only
//! shows: code, quoted lines, tables, and spans in quotation marks.

/// Stands for a span that is not the agent's own words.
const OTHERS: char = '□';

/// The end of a message: its last paragraph, or its last list with the
/// paragraph that leads to it.
#[derive(Debug, Default)]
pub struct Ending {
    pub lead: String,
    /// Empty when the message ends with a paragraph.
    pub items: Vec<String>,
}

enum Block {
    Paragraph(String),
    List(Vec<String>),
}

impl Ending {
    pub fn of(message: &str) -> Self {
        // The one before the last, and the last.
        let (mut before, mut last) = (None, None);
        let mut gap = true;
        for line in shown_lines(message) {
            let Some(line) = line else {
                gap = true;
                continue;
            };
            let words = line.trim();
            match &mut last {
                Some(Block::List(items)) if is_item(words).is_some() => {
                    items.extend(is_item(words).map(str::to_owned));
                }
                Some(Block::List(items)) if !gap || line.starts_with([' ', '\t']) => {
                    if let Some(item) = items.last_mut() {
                        item.push(' ');
                        item.push_str(words);
                    }
                }
                Some(Block::Paragraph(text)) if !gap && is_item(words).is_none() => {
                    text.push(' ');
                    text.push_str(words);
                }
                _ => {
                    before = last.take();
                    last = Some(match is_item(words) {
                        Some(item) => Block::List(vec![item.to_owned()]),
                        None => Block::Paragraph(words.trim_start_matches('#').to_owned()),
                    });
                }
            }
            // A heading is a paragraph of its own.
            gap = words.starts_with('#');
        }
        match (before, last) {
            (_, Some(Block::Paragraph(lead))) => Self {
                lead: own_words(&lead),
                items: Vec::new(),
            },
            (before, Some(Block::List(items))) => Self {
                lead: match before {
                    Some(Block::Paragraph(lead)) => own_words(&lead),
                    _ => String::new(),
                },
                items: items.iter().map(|item| own_words(item)).collect(),
            },
            (_, None) => Self::default(),
        }
    }
}

/// The lines of the message; `None` for an empty one and for one that is not
/// the agent's own prose.
fn shown_lines(message: &str) -> impl Iterator<Item = Option<&str>> {
    let mut fence: Option<(char, usize)> = None;
    message.lines().map(move |line| {
        let words = line.trim();
        let mark = words
            .chars()
            .next()
            .filter(|mark| ['`', '~'].contains(mark));
        let marks = mark.map_or(0, |mark| words.chars().take_while(|c| *c == mark).count());
        match (fence, mark) {
            (Some((open, long)), _) => {
                let closes = mark == Some(open) && marks >= long && words.len() == marks;
                if closes {
                    fence = None;
                }
                return None;
            }
            // Three marks with a mark behind them are a span on one line.
            (None, Some(mark)) if marks >= 3 && !words[marks..].contains(mark) => {
                fence = Some((mark, marks));
                return None;
            }
            _ => {}
        }
        let rule = words.len() >= 3 && words.chars().all(|c| ['-', '*', '_', ' '].contains(&c));
        let shows = words.starts_with(['>', '|']) || rule;
        (!words.is_empty() && !shows).then_some(line)
    })
}

/// The text of a list item without its mark.
fn is_item(line: &str) -> Option<&str> {
    let first = line.chars().next()?;
    let rest = match first {
        '-' | '*' | '+' => line[1..].strip_prefix(' ')?,
        '•' | '・' | '①'..='⑳' => &line[first.len_utf8()..],
        _ if first.is_ascii_alphanumeric() => {
            let digits = line.bytes().take_while(u8::is_ascii_digit).count();
            // `12.` or `b)`; a word is no mark.
            let mark = if digits == 0 { 1 } else { digits };
            if mark > 3 {
                return None;
            }
            let rest = line[mark..].strip_prefix(['.', ')', ':'])?;
            // `1.5 GB` and `a.b` are no items either.
            rest.strip_prefix(' ')?
        }
        _ => return None,
    };
    let rest = rest.trim_start();
    let boxes = ["[ ] ", "[x] ", "[X] "];
    let rest = boxes
        .iter()
        .find_map(|mark| rest.strip_prefix(mark))
        .unwrap_or(rest);
    Some(rest)
}

/// Takes out what somebody else says or what is no sentence, and the marks of
/// emphasis.
fn own_words(text: &str) -> String {
    let mut own = String::with_capacity(text.len());
    let mut rest = text;
    // Marks without a partner in the rest: looking again for each of thousands
    // would take for ever.
    let mut alone = String::new();
    while let Some(first) = rest.chars().next() {
        let width = first.len_utf8();
        let inside = &rest[width..];
        let close = match first {
            '`' | '"' => Some(first),
            '「' => Some('」'),
            '『' => Some('』'),
            '“' => Some('”'),
            '«' => Some('»'),
            _ => None,
        };
        let close = close.filter(|close| !alone.contains(*close));
        let end = close.and_then(|close| Some((close, inside.find(close)?)));
        if let (Some(close), None) = (close, end) {
            alone.push(close);
        }
        if let Some((close, end)) = end {
            own.push(OTHERS);
            rest = &inside[end + close.len_utf8()..];
        } else if rest.starts_with("http://") || rest.starts_with("https://") {
            own.push(OTHERS);
            let ends = |c: char| c.is_whitespace() || "<>()（）、。「」".contains(c);
            rest = &rest[rest.find(ends).unwrap_or(rest.len())..];
        } else {
            if !['*', '_', '~'].contains(&first) {
                own.push(first);
            }
            rest = inside;
        }
    }
    own
}
