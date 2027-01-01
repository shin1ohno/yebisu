//! Selected lines of a file, and the text a copy of them has.
use super::text;
use std::ops::Range;

/// A place in a line as it is drawn, in bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) struct Place {
    pub(crate) line: usize,
    pub(crate) byte: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Selection {
    pub(crate) from: Place,
    pub(crate) to: Place,
}

/// The end of any line.
const END: usize = usize::MAX;

impl Selection {
    /// What lies between two places, in either order.
    pub(crate) fn between(a: Place, b: Place) -> Self {
        Self {
            from: a.min(b),
            to: a.max(b),
        }
    }

    /// Whole lines, from the one to the other.
    pub(crate) fn lines(a: usize, b: usize) -> Self {
        Self {
            from: Place {
                line: a.min(b),
                byte: 0,
            },
            to: Place {
                line: a.max(b),
                byte: END,
            },
        }
    }

    /// The selection after a tap on `line`: that line, or all lines up to it
    /// from an earlier tap; none when that line alone was selected.
    pub(crate) fn tapped(before: Option<Self>, line: usize) -> Option<Self> {
        match before {
            Some(old) if old == Self::lines(line, line) => None,
            Some(old) if line < old.from.line => Some(Self::lines(line, old.to.line)),
            Some(old) => Some(Self::lines(old.from.line, line)),
            None => Some(Self::lines(line, line)),
        }
    }

    /// How many lines it touches.
    pub(crate) fn count(&self) -> usize {
        self.to.line - self.from.line + 1
    }

    /// The selected bytes of line `line`, `length` bytes long.
    pub(crate) fn on(&self, line: usize, length: usize) -> Option<Range<usize>> {
        if !(self.from.line..=self.to.line).contains(&line) {
            return None;
        }
        let start = if line == self.from.line {
            self.from.byte
        } else {
            0
        };
        let end = if line == self.to.line {
            self.to.byte
        } else {
            END
        };
        let range = start.min(length)..end.min(length);
        (!range.is_empty()).then_some(range)
    }

    /// The text to copy. `line` gives a line as the file has it and as it is
    /// drawn, or `None` for one that is no text of the file.
    pub(crate) fn copy<'a>(
        &self,
        count: usize,
        line: impl Fn(usize) -> Option<(&'a str, &'a str)>,
    ) -> String {
        let last = self.to.line.min(count.saturating_sub(1));
        let lines = (self.from.line..=last).filter_map(|index| {
            let (raw, shown) = line(index)?;
            Some(match self.on(index, shown.len()) {
                Some(range) => text::original(raw, shown, range),
                None => String::new(),
            })
        });
        lines.collect::<Vec<_>>().join("\n")
    }
}

#[cfg(test)]
#[path = "selection_tests.rs"]
mod tests;
