//! The part of a file that an editor's window shows, as lines of text, and
//! what editing does to it.

use crate::{Style, line::Glyph};
use std::sync::Arc;

/// One line of the file.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Text {
    pub(crate) glyphs: Vec<Glyph>,
    /// False for a line of which nothing is known (it was off the screen).
    pub(crate) known: bool,
    /// Columns off the screen to the left whose text was never seen.
    pub(crate) lead: usize,
    /// More text follows off the screen, to the right.
    pub(crate) cut: bool,
    /// The next line may be a part of this one: a word that did not fit.
    pub(crate) doubt: bool,
    /// Holds nothing but blanks that the editor put there itself.
    pub(crate) auto: bool,
}

impl Text {
    pub(crate) fn of(glyphs: Vec<Glyph>) -> Self {
        Self {
            glyphs,
            known: true,
            lead: 0,
            cut: false,
            doubt: false,
            auto: false,
        }
    }

    pub(crate) fn len(&self) -> usize {
        self.glyphs.len()
    }

    /// The glyphs before the first one that is not blank.
    pub(crate) fn indent(&self) -> usize {
        self.glyphs
            .iter()
            .take_while(|glyph| glyph.sym.blank())
            .count()
    }

    pub(crate) fn blank(&self) -> bool {
        self.indent() == self.len()
    }

    /// Columns taken by the glyphs before `at`.
    pub(crate) fn column(&self, at: usize) -> usize {
        let columns = self.glyphs.iter().take(at);
        self.lead + columns.map(|glyph| usize::from(glyph.width)).sum::<usize>()
    }

    /// The glyph that covers display column `column`, or the end.
    pub(crate) fn at_column(&self, column: usize) -> usize {
        let mut x = self.lead;
        for (at, glyph) in self.glyphs.iter().enumerate() {
            x += usize::from(glyph.width);
            if x > column {
                return at;
            }
        }
        self.len()
    }

    pub(crate) fn first_char(&self, at: usize) -> Option<char> {
        self.glyphs.get(at)?.sym.as_str().chars().next()
    }

    pub(crate) fn as_string(&self, to: usize) -> String {
        self.glyphs
            .iter()
            .take(to)
            .map(|glyph| glyph.sym.as_str())
            .collect()
    }
}

/// What follows the last line of a page.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum After {
    /// The file ends: the rest of the window is filler.
    End,
    /// More lines that the window does not show, or that did not fit.
    More,
}

/// A place in the page: a line and a glyph of it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub(crate) line: usize,
    pub(crate) at: usize,
}

/// The lines of one window.
#[derive(Clone, Debug)]
pub(crate) struct Page {
    pub(crate) lines: Vec<Arc<Text>>,
    /// The number of the first line where the window counts them.
    pub(crate) number: Option<u32>,
    /// The first line is the first of the file.
    pub(crate) top: bool,
    pub(crate) after: After,
    pub(crate) caret: Place,
    /// Glyphs after the caret that were deleted but still stand on the
    /// screen; what is typed next replaces them.
    pub(crate) stale: usize,
    /// Columns by which the whole window has slid to the left.
    pub(crate) shift: usize,
    /// The window's first line may have moved: the layout has to follow the
    /// caret.
    pub(crate) follow: bool,
}

impl Page {
    pub(crate) fn line(&self) -> Option<&Text> {
        self.lines.get(self.caret.line).map(|line| &**line)
    }

    pub(crate) fn line_mut(&mut self) -> Option<&mut Text> {
        self.lines.get_mut(self.caret.line).map(Arc::make_mut)
    }

    /// The line `down` rows of text below the caret (negative: above).
    pub(crate) fn near(&self, down: isize) -> Option<&Text> {
        let at = self.caret.line.checked_add_signed(down)?;
        self.lines.get(at).map(|line| &**line)
    }

    /// The caret's line is one whose text is known.
    pub(crate) fn sure(&self) -> bool {
        self.line().is_some_and(|line| line.known)
    }

    pub(crate) fn insert(&mut self, glyph: Glyph) {
        let at = self.caret.at;
        let mut replaced = 0;
        let stale = self.stale;
        let Some(line) = self.line_mut() else { return };
        let at = at.min(line.len());
        // A character takes the place of what was erased but still shows.
        let mut columns = 0;
        while replaced < stale && columns < glyph.width {
            columns += line.glyphs.get(at).map_or(1, |old| old.width);
            if at < line.len() {
                line.glyphs.remove(at);
            }
            replaced += 1;
        }
        if columns > glyph.width {
            line.glyphs.insert(at, Glyph::new(" ", glyph.style, false));
            replaced -= 1;
        }
        line.glyphs.insert(at, glyph);
        line.auto = false;
        self.caret.at = at + 1;
        self.stale -= replaced;
        self.follow = true;
    }

    /// Takes away what was erased and still shows.
    pub(crate) fn settle(&mut self) {
        let (at, stale) = (self.caret.at, std::mem::take(&mut self.stale));
        if stale > 0
            && let Some(line) = self.line_mut()
        {
            let from = at.min(line.len());
            let to = (at + stale).min(line.len());
            line.glyphs.drain(from..to);
        }
    }

    /// Ends the caret's line at the caret; `prefix` starts the new line,
    /// and `trim` drops the blanks at the start of what moves down.
    pub(crate) fn split(&mut self, prefix: Vec<Glyph>, trim: bool) {
        self.settle();
        let at = self.caret.at;
        let Some(line) = self.line_mut() else { return };
        let mut rest = line.glyphs.split_off(at.min(line.len()));
        if line.auto {
            line.glyphs.clear();
        }
        if trim {
            let blanks = rest.iter().take_while(|glyph| glyph.sym.blank()).count();
            rest.drain(..blanks);
        }
        let start = prefix.len();
        let auto = rest.is_empty() && prefix.iter().all(|glyph| glyph.sym.blank());
        let mut glyphs = prefix;
        glyphs.append(&mut rest);
        let cut = std::mem::take(&mut line.cut);
        self.lines.insert(
            self.caret.line + 1,
            Arc::new(Text {
                auto,
                cut,
                ..Text::of(glyphs)
            }),
        );
        self.caret = Place {
            line: self.caret.line + 1,
            at: start,
        };
        self.follow = true;
    }

    /// A new line of `glyphs` as line `at`, with the caret at its end.
    pub(crate) fn open(&mut self, at: usize, glyphs: Vec<Glyph>) {
        let place = Place {
            line: at,
            at: glyphs.len(),
        };
        let auto = glyphs.iter().all(|glyph| glyph.sym.blank());
        let at = at.min(self.lines.len());
        self.lines.insert(
            at,
            Arc::new(Text {
                auto,
                ..Text::of(glyphs)
            }),
        );
        self.caret = place;
        self.follow = true;
    }

    /// Joins the caret's line to the one before it, as backspace at its
    /// start does. False when there is no known line before it.
    pub(crate) fn join_up(&mut self) -> bool {
        let Some(above) = self.caret.line.checked_sub(1) else {
            return false;
        };
        if !self
            .lines
            .get(above)
            .is_some_and(|line| line.known && !line.cut)
        {
            return false;
        }
        let line = self.lines.remove(self.caret.line);
        let Some(target) = self.lines.get_mut(above).map(Arc::make_mut) else {
            return false;
        };
        let at = target.len();
        target.glyphs.extend(line.glyphs.iter().cloned());
        target.cut = line.cut;
        target.auto = false;
        self.caret = Place { line: above, at };
        self.follow = true;
        true
    }

    /// Deletes from one place to another and returns the text. The places
    /// may be on different lines; the end is not deleted.
    pub(crate) fn delete(&mut self, from: Place, to: Place) -> Option<Vec<Vec<Glyph>>> {
        if from > to || to.line >= self.lines.len() {
            return None;
        }
        let known = self.lines.get(from.line..=to.line)?;
        if known.iter().any(|line| !line.known) {
            return None;
        }
        let mut cut = Vec::new();
        for (index, line) in known.iter().enumerate() {
            let start = if index == 0 { from.at } else { 0 };
            let end = if index + from.line == to.line {
                to.at
            } else {
                line.len()
            };
            cut.push(line.glyphs.get(start..end)?.to_vec());
        }
        let tail: Vec<Glyph> = self.lines.get(to.line)?.glyphs.get(to.at..)?.to_vec();
        let open = self.lines.get(to.line)?.cut;
        let line = self.lines.get_mut(from.line).map(Arc::make_mut)?;
        line.glyphs.truncate(from.at);
        line.glyphs.extend(tail);
        line.cut = open;
        line.auto = false;
        self.lines.drain(from.line + 1..=to.line);
        self.caret = from;
        self.follow = true;
        Some(cut)
    }

    /// Deletes whole lines and returns them; the caret goes to the line that
    /// takes their place.
    pub(crate) fn delete_lines(&mut self, from: usize, to: usize) -> Option<Vec<Vec<Glyph>>> {
        let known = self.lines.get(from..=to)?;
        if known.iter().any(|line| !line.known || line.cut) {
            return None;
        }
        let cut = known.iter().map(|line| line.glyphs.clone()).collect();
        self.lines.drain(from..=to);
        if from == self.lines.len() {
            if self.after == After::More {
                // The line that moves up was never seen.
                self.lines.push(Arc::new(Text::default()));
            } else if self.lines.is_empty() {
                self.lines.push(Arc::new(Text::of(Vec::new())));
            }
        }
        self.caret = Place {
            line: from.min(self.lines.len() - 1),
            at: 0,
        };
        self.follow = true;
        Some(cut)
    }

    /// Puts the caret on the last glyph of its line at the latest: where a
    /// command mode keeps it.
    pub(crate) fn clamp(&mut self) {
        let last = self.line().map_or(0, |line| line.len().saturating_sub(1));
        self.caret.at = self.caret.at.min(last);
    }
}

/// `count` blanks in `style`.
pub(crate) fn blanks(count: usize, style: Style) -> Vec<Glyph> {
    vec![Glyph::new(" ", style, false); count]
}

/// What a vi treats as one word: blanks, letters, punctuation, and each
/// Japanese script on its own.
pub(crate) fn class(glyph: Option<&Glyph>, big: bool) -> u8 {
    let Some(c) = glyph.and_then(|glyph| glyph.sym.as_str().chars().next()) else {
        return 0;
    };
    if c.is_whitespace() {
        return 0;
    }
    if big {
        return 1;
    }
    match u32::from(c) {
        0x3001..=0x3020 | 0xff01..=0xff0f | 0xff1a..=0xff20 | 0xff3b..=0xff40 => 1,
        0x3040..=0x309f | 0x30fc => 3,
        0x30a0..=0x30ff => 4,
        0x3400..=0x9fff | 0xf900..=0xfaff => 5,
        0xac00..=0xd7a3 => 6,
        _ if c.is_alphanumeric() || c == '_' => 2,
        _ => 1,
    }
}
