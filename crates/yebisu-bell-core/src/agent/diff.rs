//! A small line diff for the devices. It is bounded: texts too large to
//! compare line by line are shown as removed and added in one piece.

use std::{collections::HashMap, ops::Range};

/// The largest table of the comparison, in cells of two bytes.
const MAX_CELLS: usize = 250_000;
const NO_FINAL_LINE_FEED: &str = "\\ No newline at end of file\n";

/// Whether the texts are whole files. Of a fragment, nobody knows its lines'
/// numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Scope {
    File,
    Fragment,
}

/// The hunks of a unified diff with `context` unchanged lines around each
/// change; empty when the texts are equal.
pub fn hunks(old: &str, new: &str, context: usize, scope: Scope) -> String {
    let (old, new) = lines(old, new, scope);
    let changes = changes(&old, &new);
    let windows_file = old.iter().chain(&new).all(|line| line.text.ends_with('\r'));
    let mut out = String::new();
    let mut rest = changes.as_slice();
    while let Some(first) = rest.first() {
        let together = rest
            .windows(2)
            .take_while(|pair| pair[1].old.start - pair[0].old.end <= 2 * context)
            .count()
            + 1;
        let (hunk, later) = rest.split_at(together);
        rest = later;
        let last = hunk.last().unwrap_or(first);
        let before = first.old.start.min(context);
        let after = (old.len() - last.old.end).min(context);
        let old_range = first.old.start - before..last.old.end + after;
        let new_range = first.new.start - before..last.new.end + after;
        match scope {
            Scope::Fragment => out.push_str("@@\n"),
            Scope::File => {
                out.push_str(&format!(
                    "@@ -{} +{} @@\n",
                    span(&old_range),
                    span(&new_range)
                ));
            }
        }
        let mut at = old_range.start;
        for change in hunk {
            push(&mut out, ' ', &old[at..change.old.start], windows_file);
            push(&mut out, '-', &old[change.old.clone()], windows_file);
            push(&mut out, '+', &new[change.new.clone()], windows_file);
            at = change.old.end;
        }
        push(&mut out, ' ', &old[at..old_range.end], windows_file);
    }
    out
}

/// Every line of `text` as added or removed.
pub(super) fn all(sign: char, text: &str) -> String {
    let (lines, _) = lines(text, "", Scope::Fragment);
    let mut out = String::new();
    push(&mut out, sign, &lines, false);
    out
}

#[derive(Clone, Copy, PartialEq, Eq, Hash)]
struct Line<'a> {
    text: &'a str,
    /// The last line of a file without a final line feed, when only one of the
    /// two texts ends that way.
    open: bool,
}

fn lines<'a>(old: &'a str, new: &'a str, scope: Scope) -> (Vec<Line<'a>>, Vec<Line<'a>>) {
    let split = |text: &'a str| -> Vec<Line<'a>> {
        text.split_inclusive('\n')
            .map(|line| Line {
                text: line.strip_suffix('\n').unwrap_or(line),
                open: false,
            })
            .collect()
    };
    let is_open = |text: &str| !text.is_empty() && !text.ends_with('\n');
    let (mut old_lines, mut new_lines) = (split(old), split(new));
    let comparable = scope == Scope::File || !(old.is_empty() || new.is_empty());
    if comparable && is_open(old) != is_open(new) {
        for (text, lines) in [(old, &mut old_lines), (new, &mut new_lines)] {
            if let Some(last) = lines.last_mut() {
                last.open = is_open(text);
            }
        }
    }
    (old_lines, new_lines)
}

/// The numbers after `-` and `+`, as git writes them.
fn span(range: &Range<usize>) -> String {
    let start = range.start + usize::from(!range.is_empty());
    if range.len() == 1 {
        start.to_string()
    } else {
        format!("{start},{}", range.len())
    }
}

fn push(out: &mut String, sign: char, lines: &[Line<'_>], windows_file: bool) {
    for line in lines {
        let text = if windows_file {
            line.text.strip_suffix('\r').unwrap_or(line.text)
        } else {
            line.text
        };
        out.push(sign);
        // A bare carriage return would be shown as a new line and could pass
        // for a line of the diff.
        out.push_str(&text.replace('\r', "␍"));
        out.push('\n');
        if line.open {
            out.push_str(NO_FINAL_LINE_FEED);
        }
    }
}

/// `old` lines replaced by `new` lines, in order and never touching.
struct Change {
    old: Range<usize>,
    new: Range<usize>,
}

fn changes<'a>(old: &[Line<'a>], new: &[Line<'a>]) -> Vec<Change> {
    let head = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(|(a, b)| a == b)
        .count();
    let (old, new) = (&old[head..old.len() - tail], &new[head..new.len() - tail]);
    if old.is_empty() && new.is_empty() {
        return Vec::new();
    }
    if old.len().saturating_mul(new.len()) > MAX_CELLS {
        return vec![Change {
            old: head..head + old.len(),
            new: head..head + new.len(),
        }];
    }
    // Numbers instead of lines, so long lines are compared once.
    let mut numbers: HashMap<Line<'a>, u32> = HashMap::new();
    let mut number = |line: &Line<'a>| {
        let next = u32::try_from(numbers.len()).unwrap_or(u32::MAX);
        *numbers.entry(*line).or_insert(next)
    };
    let a: Vec<u32> = old.iter().map(&mut number).collect();
    let b: Vec<u32> = new.iter().map(&mut number).collect();
    // `common[i][j]`: the longest common subsequence of `a[i..]` and `b[j..]`.
    // It fits: the shorter side has at most 500 lines.
    let width = b.len() + 1;
    let mut common = vec![0_u16; (a.len() + 1) * width];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            common[i * width + j] = if a[i] == b[j] {
                common[(i + 1) * width + j + 1] + 1
            } else {
                common[(i + 1) * width + j].max(common[i * width + j + 1])
            };
        }
    }
    let mut changes: Vec<Change> = Vec::new();
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            i += 1;
            j += 1;
            continue;
        }
        let start = (i, j);
        while (i < a.len() || j < b.len()) && !(i < a.len() && j < b.len() && a[i] == b[j]) {
            let removes = j == b.len()
                || (i < a.len() && common[(i + 1) * width + j] >= common[i * width + j + 1]);
            if removes {
                i += 1;
            } else {
                j += 1;
            }
        }
        changes.push(Change {
            old: head + start.0..head + i,
            new: head + start.1..head + j,
        });
    }
    changes
}
