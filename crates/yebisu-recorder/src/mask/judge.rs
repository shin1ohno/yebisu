//! Everything the rules say about one page.

use super::{
    boxes::{self, Piece},
    keys,
    page::{Page, is_frame},
    qr::{self, CodeRow},
    rules::{KEY_BLOCK, Rules, Shape, Span},
    scan::{COLOURFUL, Scanner},
    shape,
    t1::{lone_secret, public_prefix},
    taint::Draft,
};
use std::ops::Range;
use zeroize::Zeroizing;

/// A value on a page.
pub(super) struct Find {
    pub kind: &'static str,
    pub places: Vec<Range<usize>>,
    /// To recognise what was on the screen while the value grew.
    pub draft: Option<Draft>,
    /// To recognise it anywhere: values, and how many bytes of each are public.
    pub lessons: Vec<(Zeroizing<String>, usize)>,
    /// The value is a line of a private key.
    pub key_line: bool,
}

#[derive(Default)]
pub(super) struct Verdict {
    pub finds: Vec<Find>,
    pub codes: Vec<CodeRow>,
    /// A private key began on this page and did not end, or ended.
    pub key_open: Option<bool>,
}

impl Find {
    fn known(kind: &'static str, place: Range<usize>) -> Self {
        Self {
            kind,
            places: vec![place],
            draft: None,
            lessons: Vec::new(),
            key_line: false,
        }
    }

    /// `parts` are the pieces of the value, one unless it was broken. Rows can
    /// lie next to each other by chance; a word among them is covered, but it
    /// is not taken for a part of the value from then on.
    fn new(line: &str, span: Span, places: Vec<Range<usize>>, parts: &[&str]) -> Self {
        let own = parts.iter().enumerate();
        let own = own.take_while(|(at, part)| *at == 0 || shape::is_no_word(part));
        let length: usize = own.map(|(_, part)| part.len()).sum();
        let own = span.range.start..span.range.start + length;
        let lessons = lessons(span.kind, span.shape, &line[own.clone()]);
        Self {
            // Nobody types a key block letter by letter.
            draft: (span.kind != "private-key")
                .then(|| Draft::new(line, &own, !lessons.is_empty())),
            lessons,
            key_line: span.kind == "private-key",
            kind: span.kind,
            places,
        }
    }
}

/// What to remember of a value for good. A label can be wrong, and a prefix can
/// begin a style sheet's class: only what looks like a secret itself is learned.
fn lessons(kind: &'static str, shape: Shape, value: &str) -> Vec<(Zeroizing<String>, usize)> {
    if kind == "private-key" {
        // A whole key on one line, its line ends written as `\n`.
        return value
            .split(|c: char| !(c.is_ascii_alphanumeric() || "+/=".contains(c)))
            .filter(|part| part.len() >= 32)
            .enumerate()
            .map(|(at, part)| {
                let part = part.strip_prefix('n').unwrap_or(part);
                (
                    Zeroizing::new(part.to_owned()),
                    if at == 0 { 40 } else { 0 },
                )
            })
            .collect();
    }
    let by_form = shape == Shape::Known && !matches!(kind, "url-credential" | "bearer" | "webhook");
    let public = if by_form {
        public_prefix(value).min(value.len())
    } else {
        0
    };
    let is_worth = if by_form {
        value.get(public..).is_some_and(shape::is_no_word)
    } else {
        shape::is_random(value)
    };
    if is_worth {
        vec![(Zeroizing::new(value.to_owned()), public)]
    } else {
        Vec::new()
    }
}

/// Judges `page`. `continues` says that a private key began on an earlier page
/// of the same full-screen program.
pub(super) fn judge(page: &Page, rules: &Rules, scanner: &Scanner, continues: bool) -> Verdict {
    let mut verdict = Verdict::default();
    let key_block = lines(page, rules, &mut verdict);
    let mut known = Vec::new();
    rules.memory().find(&page.text, |range, key_line| {
        let line = page.line_around(&range);
        let whole = shape::with_rest(&page.text, &line, range.clone(), key_line);
        if key_line {
            known.push(whole.clone());
        }
        // The rest is learned too, so that the next letter is next to it.
        let lessons = if whole == range {
            Vec::new()
        } else {
            vec![(Zeroizing::new(page.text[whole.clone()].to_owned()), 0)]
        };
        verdict.finds.push(Find {
            lessons,
            key_line,
            ..Find::known("known-value", whole)
        });
    });
    if page.prose {
        return verdict;
    }
    let mut pieces = Vec::new();
    for row in 0..page.rows.len() {
        boxes::pieces(page, row, &mut pieces);
    }
    broken(page, rules, &pieces, &mut verdict);
    if key_block || continues || !known.is_empty() {
        let keys = keys::find(page, &pieces, continues, &known);
        verdict.key_open = keys.open;
        for (line, first) in keys.lines {
            let value = Zeroizing::new(page.text[line.clone()].to_owned());
            verdict.finds.push(Find {
                kind: "private-key",
                places: vec![line],
                draft: None,
                lessons: vec![(value, if first { 40 } else { 0 })],
                key_line: true,
            });
        }
    }
    if has_picture(page, scanner) {
        verdict.codes = qr::find(page, |at| {
            let origin = page.stretches(at..at + 1).next();
            scanner.shade_at(origin.map_or(0, |stretch| stretch.origin))
        });
    }
    verdict
}

/// Whether rows next to each other are drawn with blocks or with coloured
/// blanks: the least a corner of a QR code needs.
fn has_picture(page: &Page, scanner: &Scanner) -> bool {
    let coloured = scanner.paper_changes(page.oldest..page.newest) >= COLOURFUL;
    let mut together = 0;
    page.rows.iter().any(|row| {
        let drawn = row.blocks || {
            let mut parts = page.stretches(row.range()).map(|part| part.origin);
            let first = parts.next().filter(|_| coloured);
            let last = parts.next_back().or(first);
            first.zip(last).is_some_and(|(first, last)| {
                scanner.paper_changes(first.min(last)..first.max(last)) >= 3
            })
        };
        together = if drawn { together + 1 } else { 0 };
        together >= 4
    })
}

/// Values inside one line. The answer is whether a private key may be here.
fn lines(page: &Page, rules: &Rules, verdict: &mut Verdict) -> bool {
    // Which rules each line asks for; most lines ask for none.
    let mut asked: Vec<(usize, u64)> = Vec::new();
    let mut key_block = false;
    rules.anchors(&page.text, |end, wants| {
        key_block |= wants & KEY_BLOCK != 0;
        let row = page.rows.partition_point(|row| row.end < end);
        match asked.last_mut() {
            Some((last, all)) if *last == row => *all |= wants,
            _ => asked.push((row, wants)),
        }
    });
    let mut asked = asked.into_iter().peekable();
    // A random value on a line of its own is found when the next line is known:
    // a column of long words is data.
    let mut lone: Option<Range<usize>> = None;
    let mut after_word = false;
    for rows in page.lines() {
        let bytes = page.bytes_of(&rows);
        let line = &page.text[bytes.clone()];
        let mut wants = 0;
        while let Some((_, all)) = asked.next_if(|(row, _)| *row < rows.end) {
            wants |= all;
        }
        let shift = |range: &Range<usize>| bytes.start + range.start..bytes.start + range.end;
        if wants != 0 {
            for span in rules.spans(line, wants) {
                let place = shift(&span.range);
                let value = &line[span.range.clone()];
                verdict
                    .finds
                    .push(Find::new(line, span, vec![place], &[value]));
            }
        }
        if page.prose {
            continue;
        }
        let is_word = shape::is_long_word(line);
        if let Some(last) = lone.take().filter(|_| !is_word) {
            verdict.finds.push(alone(page, last));
        }
        if !after_word {
            lone = lone_secret(line).map(|range| shift(&range));
        }
        after_word = is_word;
    }
    if let Some(last) = lone.filter(|_| !page.goes_on) {
        verdict.finds.push(alone(page, last));
    }
    key_block
}

fn alone(page: &Page, place: Range<usize>) -> Find {
    let value = page.text[place.clone()].to_owned();
    Find {
        lessons: vec![(Zeroizing::new(value), 0)],
        ..Find::known("isolated-random", place)
    }
}

/// Values that a program broke over rows.
fn broken(page: &Page, rules: &Rules, pieces: &[Piece], verdict: &mut Verdict) {
    for chain in boxes::chains(page, pieces) {
        for span in rules.spans_of(&chain.text) {
            let Some(full) = chain.crosses(&span.range) else {
                continue; // found on its own row
            };
            if full || span.shape == Shape::Known {
                let places = chain.in_page(&span.range);
                let parts: Vec<&str> = places
                    .iter()
                    .map(|place| &page.text[place.clone()])
                    .collect();
                let find = Find::new(&chain.text, span, places.clone(), &parts);
                verdict.finds.push(find);
            }
        }
    }
}

/// A value at the end of a line that may still grow.
pub(super) struct Open {
    pub place: Range<usize>,
    /// A prefix or a label says what it is. Otherwise it is only half a word,
    /// and the other half may tell.
    pub is_secret: bool,
    pub draft: Draft,
}

/// Looks at the ends of the lines of `page`. `cursor` is the position in the
/// text right before the cursor.
pub(super) fn unfinished(page: &Page, rules: &Rules, cursor: Option<usize>) -> Vec<Open> {
    let mut open = Vec::new();
    let mut check = |place: Range<usize>| {
        let text = &page.text[place.clone()];
        let typed = cursor == Some(place.end);
        let half = || Some((shape::half_token(text).filter(|_| typed)?, false));
        if let Some((value, is_secret)) = rules.unfinished(text, typed).or_else(half) {
            open.push(Open {
                draft: Draft::new(text, &value, false),
                place: place.start + value.start..place.start + value.end,
                is_secret,
            });
        }
    };
    let mut pieces = Vec::new();
    for rows in page.lines() {
        if rows.len() > 1 {
            let bytes = page.bytes_of(&rows);
            let text = page.text[bytes.clone()].trim_end_matches(|c: char| c == ' ' || is_frame(c));
            check(bytes.start..bytes.start + text.len());
        } else {
            pieces.clear();
            boxes::pieces(page, rows.start, &mut pieces);
            for piece in &pieces {
                check(piece.text.clone());
            }
        }
    }
    open
}

#[cfg(test)]
#[path = "judge_tests.rs"]
mod tests;
