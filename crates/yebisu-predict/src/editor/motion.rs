//! Where the motions and text objects of a vi go.

use super::text::{After, Page, Place, Text, class};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Reach {
    /// Up to the place, without its glyph.
    Before,
    /// With the glyph at the place.
    With,
    /// All of the lines.
    Lines,
}

/// Where a motion goes; `None` when that cannot be known.
pub(super) type Target = Option<(Place, Reach)>;

/// Whether a motion (or a doubled operator) has all its keys.
pub(super) fn complete(motion: &[char], verb: char) -> bool {
    match motion {
        [] => false,
        [first] if *first == verb => true,
        [first] => {
            !matches!(first, 'f' | 'F' | 't' | 'T' | 'g' | '\'' | '`' | '[' | ']')
                && !(matches!(first, 'i' | 'a') && verb != 'g')
        }
        _ => true,
    }
}

pub(super) fn reach(
    page: &Page,
    motion: &[char],
    count: Option<usize>,
    sought: Option<(char, char)>,
    operator: bool,
) -> Target {
    let from = page.caret;
    let line = page.line()?;
    let times = count.unwrap_or(1);
    let on = |at: usize| Place {
        line: from.line,
        at,
    };
    let (&first, rest) = motion.split_first()?;
    Some(match first {
        'h' => (on(from.at.saturating_sub(times)), Reach::Before),
        'l' | ' ' => (on((from.at + times).min(line.len())), Reach::Before),
        '0' => (on(0), Reach::Before),
        '^' | '_' if times == 1 => (on(line.indent()), Reach::Before),
        '$' if times == 1 && !line.cut => {
            let last = line.len().saturating_sub(usize::from(!operator));
            (on(last), Reach::Before)
        }
        'j' | 'k' => {
            let times = isize::try_from(times).ok()?;
            let down = if first == 'j' { times } else { -times };
            let to = from.line.checked_add_signed(down)?;
            (to < page.lines.len()).then_some((Place { line: to, at: 0 }, Reach::Lines))?
        }
        'w' | 'W' => (words(page, times, first == 'W', operator)?, Reach::Before),
        'e' | 'E' => (word_ends(page, times, first == 'E')?, Reach::With),
        'b' | 'B' => (words_back(page, times, first == 'B')?, Reach::Before),
        'f' | 't' | 'F' | 'T' => search(line, from, first, *rest.first()?, times)?,
        ';' => {
            let (kind, c) = sought?;
            // A `t` would stop where it stands.
            (kind == 'f' || kind == 'F').then_some(())?;
            search(line, from, kind, c, times)?
        }
        'g' if rest.first() == Some(&'g') => {
            let to = line_number(page, count.unwrap_or(1))?;
            (Place { line: to, at: 0 }, Reach::Lines)
        }
        'G' => match count {
            Some(number) => (
                Place {
                    line: line_number(page, number)?,
                    at: 0,
                },
                Reach::Lines,
            ),
            None if page.after == After::End => (
                Place {
                    line: page.lines.len() - 1,
                    at: 0,
                },
                Reach::Lines,
            ),
            None => return None,
        },
        '+' | '\r' => {
            let to = from.line + times;
            let line = page.lines.get(to)?;
            (
                Place {
                    line: to,
                    at: line.indent(),
                },
                Reach::Lines,
            )
        }
        _ => return None,
    })
}

/// The index of the file's line `number`, if the window has it.
fn line_number(page: &Page, number: usize) -> Option<usize> {
    let first = match page.number {
        Some(first) => usize::try_from(first).ok()?,
        None if page.top => 1,
        None => return None,
    };
    let index = number.max(1).checked_sub(first)?;
    page.lines.get(index)?.known.then_some(index)
}

fn search(line: &Text, from: Place, kind: char, c: char, times: usize) -> Target {
    let hit = |at: &usize| line.first_char(*at) == Some(c);
    let forward = matches!(kind, 'f' | 't');
    let found = if forward {
        (from.at + 1..line.len()).filter(hit).nth(times - 1)?
    } else {
        (0..from.at).rev().filter(hit).nth(times - 1)?
    };
    let at = match kind {
        't' => found - 1,
        'T' => found + 1,
        _ => found,
    };
    let reach = if forward { Reach::With } else { Reach::Before };
    Some((
        Place {
            line: from.line,
            at,
        },
        reach,
    ))
}

/// The next `count` starts of words. An operator does not take the end of
/// the last line's text along.
fn words(page: &Page, count: usize, big: bool, operator: bool) -> Option<Place> {
    let mut place = page.caret;
    for turn in 0..count {
        let line = page.lines.get(place.line).filter(|line| line.known)?;
        let start = class(line.glyphs.get(place.at), big);
        let mut at = place.at;
        while at < line.len() && class(line.glyphs.get(at), big) == start && start != 0 {
            at += 1;
        }
        while at < line.len() && class(line.glyphs.get(at), big) == 0 {
            at += 1;
        }
        if at < line.len() {
            place.at = at;
            continue;
        }
        if line.cut {
            return None;
        }
        if operator && turn + 1 == count {
            place.at = line.len();
            return Some(place);
        }
        // On to the next line that is not only blanks; an empty one counts.
        let mut row = place.line + 1;
        loop {
            let Some(next) = page.lines.get(row) else {
                if page.after == After::More {
                    return None;
                }
                return Some(Place {
                    line: place.line,
                    at: line.len().saturating_sub(1),
                });
            };
            if !next.known {
                return None;
            }
            if next.len() == 0 {
                place = Place { line: row, at: 0 };
                break;
            }
            if !next.blank() {
                place = Place {
                    line: row,
                    at: next.indent(),
                };
                break;
            }
            row += 1;
        }
    }
    Some(place)
}

fn word_ends(page: &Page, count: usize, big: bool) -> Option<Place> {
    let mut place = page.caret;
    for _ in 0..count {
        let mut at = place.at + 1;
        loop {
            let line = page.lines.get(place.line).filter(|line| line.known)?;
            while at < line.len() && class(line.glyphs.get(at), big) == 0 {
                at += 1;
            }
            if at < line.len() {
                let kind = class(line.glyphs.get(at), big);
                while at + 1 < line.len() && class(line.glyphs.get(at + 1), big) == kind {
                    at += 1;
                }
                if line.cut && at + 1 == line.len() {
                    return None;
                }
                place.at = at;
                break;
            }
            place.line += 1;
            at = 0;
        }
    }
    Some(place)
}

fn words_back(page: &Page, count: usize, big: bool) -> Option<Place> {
    let mut place = page.caret;
    for _ in 0..count {
        let mut at = place.at;
        loop {
            let line = page.lines.get(place.line).filter(|line| line.known)?;
            while at > 0 && class(line.glyphs.get(at - 1), big) == 0 {
                at -= 1;
            }
            if at > 0 {
                let kind = class(line.glyphs.get(at - 1), big);
                while at > 0 && class(line.glyphs.get(at - 1), big) == kind {
                    at -= 1;
                }
                place.at = at;
                break;
            }
            let Some(above) = place.line.checked_sub(1) else {
                return page.top.then_some(Place { line: 0, at: 0 });
            };
            place.line = above;
            at = page.lines.get(above)?.len();
            if at == 0 {
                place.at = 0;
                break;
            }
        }
    }
    Some(place)
}

/// Where a text object begins and ends, if there is one.
type Object = Option<(Place, Place, Reach)>;

/// `iw`, `i"`, `a(` and the like on the caret's line. The outer `None` means
/// that this is no such object.
pub(super) fn object(page: &Page, motion: &[char]) -> Option<Object> {
    let [kind @ ('i' | 'a'), what] = motion else {
        return None;
    };
    let from = page.caret;
    let line = page.line()?;
    let on = |at: usize| Place {
        line: from.line,
        at,
    };
    let around = *kind == 'a';
    let glyph = |at: usize| line.first_char(at);
    let range = match what {
        'w' | 'W' => {
            let big = *what == 'W';
            let kind = class(line.glyphs.get(from.at), big);
            let same = |at: usize| class(line.glyphs.get(at), big) == kind;
            let mut start = from.at;
            while start > 0 && same(start - 1) {
                start -= 1;
            }
            let mut end = from.at;
            while end < line.len() && same(end) {
                end += 1;
            }
            if around {
                let blank = end;
                while end < line.len() && class(line.glyphs.get(end), big) == 0 {
                    end += 1;
                }
                if end == blank {
                    while start > 0 && class(line.glyphs.get(start - 1), big) == 0 {
                        start -= 1;
                    }
                }
            }
            (!line.cut).then_some((start, end))
        }
        '"' | '\'' | '`' => {
            let marks: Vec<usize> = (0..line.len())
                .filter(|&at| glyph(at) == Some(*what))
                .collect();
            let (pairs, _) = marks.as_chunks::<2>();
            pairs
                .iter()
                .find(|[_, close]| *close >= from.at)
                .map(|[open, close]| (*open + 1, *close))
                .filter(|_| !around)
        }
        '(' | ')' | 'b' | '[' | ']' | '{' | '}' | 'B' => {
            let (open, close) = match what {
                '(' | ')' | 'b' => ('(', ')'),
                '[' | ']' => ('[', ']'),
                _ => ('{', '}'),
            };
            let start = (0..=from.at)
                .rev()
                .scan(0_i32, |depth, at| {
                    if glyph(at) == Some(close) && at != from.at {
                        *depth += 1;
                    }
                    if glyph(at) == Some(open) {
                        *depth -= 1;
                    }
                    Some((at, *depth))
                })
                .find(|(_, depth)| *depth < 0)
                .map(|(at, _)| at);
            start.and_then(|start| {
                let mut depth = 0;
                (start..line.len())
                    .find(|&at| {
                        if glyph(at) == Some(open) {
                            depth += 1;
                        }
                        if glyph(at) == Some(close) {
                            depth -= 1;
                        }
                        depth == 0
                    })
                    .map(|end| {
                        if around {
                            (start, end + 1)
                        } else {
                            (start + 1, end)
                        }
                    })
            })
        }
        _ => None,
    };
    Some(range.map(|(start, end)| (on(start), on(end), Reach::Before)))
}
