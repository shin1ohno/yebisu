//! A shell command cut where one command ends and the next begins (`&&`,
//! `||`, `;`, `|` and a line break), so each stands on a row of its own.
//! Only the drawing changes: nothing is left out or moved. Where the quotes
//! do not add up, or a here-document begins, the text stays as it is.

/// One row of a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Segment {
    pub(crate) text: String,
    /// It goes on in the line above: the break before it is drawn, not
    /// written.
    pub(crate) joined: bool,
}

pub(crate) fn split(command: &str) -> Vec<Segment> {
    cut(command).unwrap_or_else(|| {
        command
            .lines()
            .map(|line| Segment {
                text: line.to_owned(),
                joined: false,
            })
            .collect()
    })
}

/// `None` when this small reading of the shell does not fit the text.
fn cut(command: &str) -> Option<Vec<Segment>> {
    let mut segments = Vec::new();
    let mut current = String::new();
    let mut joined = false;
    let mut quote = None;
    let mut depth = 0usize;
    let mut comment = false;
    let mut chars = command.chars().peekable();
    let mut push = |current: &mut String, joined: &mut bool, next: bool| {
        segments.push(Segment {
            text: std::mem::take(current),
            joined: std::mem::replace(joined, next),
        });
    };
    while let Some(ch) = chars.next() {
        if ch == '\n' {
            comment = false;
            push(&mut current, &mut joined, false);
            continue;
        }
        if comment {
            current.push(ch);
            continue;
        }
        match (quote, ch) {
            (Some('\''), '\'') | (Some('"'), '"') | (Some('`'), '`') => {
                quote = None;
                current.push(ch);
            }
            (Some('\''), _) => current.push(ch),
            (_, '\\') => {
                current.push(ch);
                if let Some(next) = chars.next_if(|next| *next != '\n') {
                    current.push(next);
                }
            }
            (Some(_), _) => current.push(ch),
            (None, '\'' | '"' | '`') => {
                quote = Some(ch);
                current.push(ch);
            }
            (None, '#') if current.is_empty() || current.ends_with(' ') => {
                comment = true;
                current.push(ch);
            }
            (None, '(' | '{') => {
                depth += 1;
                current.push(ch);
            }
            (None, ')' | '}') => {
                depth = depth.saturating_sub(1);
                current.push(ch);
            }
            (None, '<') if chars.peek() == Some(&'<') => return None,
            (None, '&' | '|' | ';') if depth == 0 => {
                let twice = ch != ';' && chars.next_if_eq(&ch).is_some();
                // `&` alone redirects (`2>&1`, `&>`) or sends to the
                // background; it ends no row.
                if ch == '&' && !twice {
                    current.push(ch);
                    continue;
                }
                push(&mut current, &mut joined, true);
                current.push(ch);
                if twice {
                    current.push(ch);
                }
            }
            (None, _) => current.push(ch),
        }
    }
    if quote.is_some() {
        return None;
    }
    push(&mut current, &mut joined, false);
    for segment in &mut segments {
        if segment.joined {
            segment.text = segment.text.trim_start().to_owned();
        }
        segment.text.truncate(segment.text.trim_end().len());
    }
    Some(segments)
}

#[cfg(test)]
#[path = "segments_tests.rs"]
mod tests;
