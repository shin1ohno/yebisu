//! How agent input boxes put a text on rows: pure functions from the text and
//! a width to cells, checked against the running programs with
//! tools/typing-lab/box.
//!
//! Written anew, no code copied. Claude Code behaves like the published
//! `wrap-ansi` (MIT) with `hard` and without `trim`, less the blanks at the
//! start of a continued row. Codex's rule and its word separators follow its
//! source (openai/codex rust-v0.180.0, Apache-2.0: tui/src/bottom_pane/
//! textarea.rs, textarea/wrapping.rs), which builds on `textwrap` (MIT).

use crate::{Style, line::Glyph};

/// The character that stands for a newline key inside a text.
pub(crate) const NEWLINE: &str = "\n";

/// Which program's rule fills the rows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Rule {
    /// Claude Code: a word that does not fit moves to the next row, a word
    /// longer than a row is cut, and blanks at the start of a continued row
    /// are swallowed. The caret may stand one past the last column.
    Words,
    /// Codex: breaks where Unicode allows one (UAX #14) and after hyphens.
    /// Blanks at a break hang off the row, and a full row has an empty one
    /// after it for the caret.
    Breaks,
}

/// A text on rows, in columns and rows from the text's first cell.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Rows {
    /// Where each glyph is drawn; `None` for a newline or a swallowed blank.
    pub(crate) glyphs: Vec<Option<(u16, u16)>>,
    /// Where the caret stands before each glyph, and after the last one.
    pub(crate) carets: Vec<(u16, u16)>,
    pub(crate) count: u16,
}

/// What may stand between two rows of a text read off the screen.
pub(crate) const JOINTS: [&str; 3] = ["", " ", NEWLINE];

/// One mark for a row end that several of `JOINTS` explain, as a private
/// character: never typed, never drawn.
pub(crate) fn doubt(fits: [bool; 3]) -> Glyph {
    let bits = fits
        .iter()
        .rev()
        .fold(0, |bits, &fit| bits << 1 | u32::from(fit));
    let mark = char::from_u32(0xf_0000 + bits).unwrap_or('\n');
    let mut glyph = Glyph::new(mark.encode_utf8(&mut [0; 4]), Style::default(), false);
    glyph.width = 0;
    glyph
}

/// The readings of a doubtful row end; none for any other glyph.
fn readings(glyph: &Glyph) -> Vec<&'static str> {
    let bits = match glyph.sym.as_str().chars().next() {
        Some(mark @ '\u{f0001}'..='\u{f0007}') => u32::from(mark) - 0xf_0000,
        _ => return Vec::new(),
    };
    let fits = |&(at, _): &(usize, &&str)| bits >> at & 1 == 1;
    let joints = JOINTS.iter().enumerate().filter(fits);
    joints.map(|(_, joint)| *joint).collect()
}

pub(crate) fn is_doubtful(glyph: &Glyph) -> bool {
    !readings(glyph).is_empty()
}

/// One joint as the glyph a text holds for it; none for no character.
pub(crate) fn joint(symbol: &str) -> Option<Glyph> {
    if symbol.is_empty() {
        return None;
    }
    let mut glyph = Glyph::new(symbol, Style::default(), false);
    glyph.width = u8::from(symbol != NEWLINE);
    Some(glyph)
}

pub(crate) fn is_newline(glyph: &Glyph) -> bool {
    glyph.sym.as_str() == NEWLINE
}

/// Places `text` on rows of `width` columns. `None` when the width or the
/// text is beyond what the rule is known for, or when the places depend on
/// what a doubtful row end was.
pub(crate) fn rows(text: &[Glyph], rule: Rule, width: u16) -> Option<Rows> {
    if width < 8 {
        return None;
    }
    if !text.iter().any(is_doubtful) {
        return certain(text, rule, width);
    }
    let read = |choice: usize| {
        let mut plain = Vec::with_capacity(text.len());
        let mut from = Vec::with_capacity(text.len());
        for (at, glyph) in text.iter().enumerate() {
            let options = readings(glyph);
            let glyph = match options.get(choice).or(options.last()) {
                Some(symbol) => joint(symbol),
                None => Some(glyph.clone()),
            };
            if let Some(glyph) = glyph {
                plain.push(glyph);
                from.push(at);
            }
        }
        let laid = certain(&plain, rule, width)?;
        let mut out = Rows {
            glyphs: vec![None; text.len()],
            carets: vec![(0, 0); text.len() + 1],
            count: laid.count,
        };
        for (index, &at) in from.iter().enumerate() {
            *out.glyphs.get_mut(at)? = *laid.glyphs.get(index)?;
            *out.carets.get_mut(at)? = *laid.carets.get(index)?;
        }
        *out.carets.last_mut()? = *laid.carets.last()?;
        // The caret before a doubtful end stands behind the row's last glyph.
        for (at, glyph) in text.iter().enumerate() {
            if is_doubtful(glyph) {
                let before = at.checked_sub(1).and_then(|at| {
                    let (x, y) = (*out.glyphs.get(at)?)?;
                    Some((x + u16::from(text.get(at)?.width), y))
                });
                *out.glyphs.get_mut(at)? = None;
                *out.carets.get_mut(at)? = before?;
            }
        }
        Some(out)
    };
    let first = read(0)?;
    let agrees = |choice: usize| read(choice).is_some_and(|other| other == first);
    (agrees(1) && agrees(2)).then_some(first)
}

/// `rows` for a text without doubtful row ends.
pub(crate) fn certain(text: &[Glyph], rule: Rule, width: u16) -> Option<Rows> {
    let mut out = Rows {
        glyphs: vec![None; text.len()],
        carets: vec![(0, 0); text.len() + 1],
        count: 0,
    };
    let mut from = 0;
    loop {
        let to = text
            .iter()
            .skip(from)
            .position(is_newline)
            .map_or(text.len(), |at| from + at);
        let line = text.get(from..to)?;
        let starts = match rule {
            Rule::Words => words(line, usize::from(width)),
            Rule::Breaks => breaks(line, usize::from(width))?,
        };
        match rule {
            Rule::Words => out.put_words(line, from, &starts)?,
            Rule::Breaks => out.put_breaks(line, from, &starts, width)?,
        }
        if to == text.len() {
            return Some(out);
        }
        from = to + 1;
    }
}

fn wide(text: &[Glyph]) -> usize {
    text.iter().map(|glyph| usize::from(glyph.width)).sum()
}

fn blank(glyph: &Glyph) -> bool {
    glyph.sym.as_str() == " "
}

/// Any blank that a trim removes, the full-width space included.
fn trimmed(glyph: &Glyph) -> bool {
    glyph.sym.as_str().chars().all(char::is_whitespace)
}

/// A blank a row may be broken at: not the three no-break spaces.
fn loose(glyph: &Glyph) -> bool {
    trimmed(glyph) && !matches!(glyph.sym.as_str(), "\u{a0}" | "\u{2007}" | "\u{202f}")
}

/// Where the rows of one line without newlines start, the first at 0.
fn words(line: &[Glyph], width: usize) -> Vec<usize> {
    let mut starts = vec![0];
    let mut used = 0;
    let mut at = 0;
    for (index, word) in line.split(blank).enumerate() {
        if index > 0 {
            // The blank before this word, which opens a row when the last
            // one is full.
            if used >= width {
                starts.push(at);
                used = 0;
            }
            used += 1;
            at += 1;
        }
        let length = wide(word);
        if length > width {
            let here = 1 + (length.saturating_sub((width - used.min(width)) + 1)) / width;
            let below = (length - 1) / width;
            if below < here {
                starts.push(at);
                used = 0;
            }
            for (offset, glyph) in word.iter().enumerate() {
                let next = usize::from(glyph.width);
                if used + next > width {
                    if starts.last() != Some(&(at + offset)) {
                        starts.push(at + offset);
                    }
                    used = 0;
                }
                used += next;
                if used == width && offset + 1 < word.len() {
                    starts.push(at + offset + 1);
                    used = 0;
                }
            }
        } else {
            if used + length > width && used > 0 && length > 0 {
                starts.push(at);
                used = 0;
            }
            used += length;
        }
        at += word.len();
    }
    starts
}

/// Where the rows of one line without newlines start; the end of the line
/// counts as a start when its last row is full.
fn breaks(line: &[Glyph], width: usize) -> Option<Vec<usize>> {
    // A full-width space beside a plain one: Codex's two passes disagree on
    // it in ways not worth copying.
    let odd = |pair: &[Glyph]| pair.iter().all(loose) && !pair.iter().all(blank);
    if line.windows(2).any(odd) {
        return None;
    }
    let ends = units(line)?;
    let cuts = cuts(line, &ends, width);
    let content = line
        .iter()
        .rposition(|glyph| !loose(glyph))
        .map_or(0, |at| at + 1);
    let mut starts = vec![0];
    let (mut used, mut texted, mut spaced) = (0, false, false);
    for (index, glyph) in line.iter().enumerate() {
        let next = usize::from(glyph.width);
        let soft = loose(glyph);
        // A piece may hold blanks itself ("foo !"): what is left of it after
        // one is checked again.
        let fresh = index > 0 && ends.binary_search(&index).is_ok();
        if texted && if spaced { !soft } else { fresh } {
            let after = |ends: &[usize]| ends.iter().copied().find(|&end| end > index);
            let mut end = after(&ends).unwrap_or(line.len());
            while line.get(end.checked_sub(1)?).is_some_and(blank) {
                end -= 1;
            }
            if spaced && let Some(mut cut) = after(&cuts) {
                while line.get(cut).is_some_and(blank) {
                    cut += 1;
                }
                end = end.min(cut);
            }
            if used + wide(line.get(index..end)?) > width {
                starts.push(index);
                (used, texted) = (0, false);
            }
        }
        let hangs = texted && soft && index + 1 < content;
        if !hangs && used > 0 && used + next > width {
            starts.push(index);
            (used, texted) = (0, false);
        }
        used += next;
        texted |= !soft;
        spaced = soft;
    }
    if used >= width {
        starts.push(line.len());
    }
    Some(starts)
}

/// Where pieces longer than a row are cut.
fn cuts(line: &[Glyph], ends: &[usize], width: usize) -> Vec<usize> {
    let mut cuts = Vec::new();
    let mut from = 0;
    for &end in ends {
        let unit = line.get(from..end).unwrap_or_default();
        if wide(unit) > width {
            let mut used = 0;
            for (offset, glyph) in unit.iter().enumerate() {
                let next = usize::from(glyph.width);
                if used > 0 && used + next > width {
                    cuts.push(from + offset);
                    used = 0;
                }
                used += next;
            }
        }
        from = end;
    }
    cuts
}

/// The ends of the pieces a line may be broken into, in glyphs.
fn units(line: &[Glyph]) -> Option<Vec<usize>> {
    if line.is_empty() {
        return Some(Vec::new());
    }
    let mut text = String::new();
    let mut bytes = Vec::with_capacity(line.len());
    for glyph in line {
        text.push_str(glyph.sym.as_str());
        bytes.push(text.len());
    }
    let mut ends = Vec::new();
    for (byte, _) in unicode_linebreak::linebreaks(&text) {
        let end = bytes.binary_search(&byte).ok()? + 1;
        // A hyphen breaks only between letters or digits.
        if end == line.len() || line.get(end - 1)?.sym.as_str() != "-" {
            ends.push(end);
        }
    }
    // textwrap drops the last break it is told of as the end of the line, and
    // it is not told of one behind a hyphen.
    if line.last()?.sym.as_str() == "-" {
        let last = ends.pop();
        ends.pop();
        ends.extend(last);
    }
    let letter = |at: usize| {
        line.get(at)
            .is_some_and(|glyph| glyph.sym.as_str().chars().all(char::is_alphanumeric))
    };
    for at in 1..line.len().saturating_sub(1) {
        if line.get(at)?.sym.as_str() == "-" && letter(at - 1) && letter(at + 1) {
            ends.push(at + 1);
        }
    }
    ends.sort_unstable();
    ends.dedup();
    Some(ends)
}

impl Rows {
    fn next_row(&mut self) -> Option<u16> {
        let row = self.count;
        self.count = self.count.checked_add(1)?;
        Some(row)
    }

    fn set(&mut self, at: usize, caret: (u16, u16), shown: bool) {
        if let Some(slot) = self.carets.get_mut(at) {
            *slot = caret;
        }
        if shown && let Some(slot) = self.glyphs.get_mut(at) {
            *slot = Some(caret);
        }
    }

    fn put_words(&mut self, line: &[Glyph], from: usize, starts: &[usize]) -> Option<()> {
        for (nth, &start) in starts.iter().enumerate() {
            let end = starts.get(nth + 1).copied().unwrap_or(line.len());
            let row = self.next_row()?;
            let (mut x, mut leading) = (0, nth > 0);
            for (offset, glyph) in line.get(start..end)?.iter().enumerate() {
                leading &= trimmed(glyph);
                self.set(from + start + offset, (x, row), !leading);
                if !leading {
                    x += u16::from(glyph.width);
                }
            }
            self.set(from + end, (x, row), false);
        }
        Some(())
    }

    fn put_breaks(
        &mut self,
        line: &[Glyph],
        from: usize,
        starts: &[usize],
        width: u16,
    ) -> Option<()> {
        for (nth, &start) in starts.iter().enumerate() {
            let end = starts.get(nth + 1).copied().unwrap_or(line.len());
            let row = self.next_row()?;
            let more = nth + 1 < starts.len();
            let mut x = 0;
            for (offset, glyph) in line.get(start..end)?.iter().enumerate() {
                // Blanks hanging off the row: the caret among them stands
                // where the text goes on.
                let caret = match (x < width, more) {
                    (true, _) => (x, row),
                    (false, true) => (0, row + 1),
                    (false, false) => (width - 1, row),
                };
                x = x.saturating_add(u16::from(glyph.width));
                self.set(from + start + offset, caret, x <= width);
            }
            if !more {
                self.set(from + end, (x.min(width - 1), row), false);
            }
        }
        Some(())
    }
}

#[cfg(test)]
#[path = "wrap_tests.rs"]
pub(crate) mod tests;
