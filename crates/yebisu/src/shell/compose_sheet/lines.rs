//! The message as drawn lines. Painting, taps, the caret and the IME all read
//! this one layout, so a candidate window is where the text is.
use gpui::{Bounds, Pixels, Point, SharedString, WrappedLine, point, px, size};
use std::ops::Range;

/// What the lines are drawn with; a change draws every line again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Shape {
    pub(crate) width: Pixels,
    pub(crate) font_size: Pixels,
    pub(crate) line_height: Pixels,
}

/// One line of the text, wrapped into rows.
struct Line {
    /// The byte in the text where the line starts.
    start: usize,
    text: SharedString,
    /// The bytes of the line that are underlined.
    underlined: Vec<Range<usize>>,
    drawn: WrappedLine,
    top: Pixels,
}

/// A row of a line: its bytes in the line, and its left edge before wrapping.
struct Row {
    bytes: Range<usize>,
    left: Pixels,
}

#[derive(Default)]
pub(crate) struct Lines {
    shape: Shape,
    lines: Vec<Line>,
    height: Pixels,
}

impl Line {
    fn rows(&self) -> impl Iterator<Item = Row> + '_ {
        let runs = self.drawn.runs();
        let starts = self.drawn.wrap_boundaries().iter().filter_map(move |at| {
            let glyph = runs.get(at.run_ix)?.glyphs.get(at.glyph_ix)?;
            Some((glyph.index, glyph.position.x))
        });
        let mut next = starts.collect::<Vec<_>>().into_iter().peekable();
        let mut here = Some((0, px(0.)));
        std::iter::from_fn(move || {
            let (start, left) = here.take()?;
            here = next.next();
            let end = here.map_or(self.text.len(), |(index, _)| index);
            Some(Row {
                bytes: start..end,
                left,
            })
        })
    }

    fn x(&self, index: usize) -> Pixels {
        self.drawn.unwrapped_layout.x_for_index(index)
    }

    /// The byte in `row` whose left edge is nearest to `x`. GPUI's own answer
    /// (`closest_index_for_x`) puts every point of the last glyph after it.
    fn nearest(&self, row: &Row, x: Pixels) -> usize {
        let mut nearest = (row.bytes.end, self.x(row.bytes.end) - row.left - x);
        for glyph in self.drawn.runs().iter().flat_map(|run| &run.glyphs) {
            let distance = glyph.position.x - row.left - x;
            if row.bytes.contains(&glyph.index) && distance.abs() < nearest.1.abs() {
                nearest = (glyph.index, distance);
            }
        }
        nearest.0
    }

    fn end(&self) -> usize {
        self.start + self.text.len()
    }
}

impl Lines {
    pub(crate) fn shape(&self) -> Shape {
        self.shape
    }

    /// The height of all rows; an empty text has one row.
    pub(crate) fn height(&self) -> Pixels {
        self.height
    }

    /// Lays `text` out. `draw` shapes one line with its underlined bytes; it
    /// is called only for the lines that changed.
    pub(crate) fn update(
        &mut self,
        text: &str,
        underlined: &[Range<usize>],
        shape: Shape,
        mut draw: impl FnMut(SharedString, &[Range<usize>]) -> WrappedLine,
    ) {
        let mut start = 0;
        let wanted: Vec<(usize, &str, Vec<Range<usize>>)> = text
            .split('\n')
            .map(|line| {
                let from = start;
                start += line.len() + 1;
                let inside = underlined
                    .iter()
                    .map(|range| {
                        range.start.clamp(from, from + line.len()) - from
                            ..range.end.clamp(from, from + line.len()) - from
                    })
                    .filter(|range| !range.is_empty())
                    .collect();
                (from, line, inside)
            })
            .collect();
        let mut old = std::mem::take(&mut self.lines);
        if self.shape != shape {
            old.clear();
            self.shape = shape;
        }
        let same = |line: &Line, (_, text, underlined): &(usize, &str, Vec<Range<usize>>)| {
            line.text.as_ref() == *text && line.underlined == *underlined
        };
        let front = old
            .iter()
            .zip(&wanted)
            .take_while(|(line, wanted)| same(line, wanted))
            .count();
        let back = old[front..]
            .iter()
            .rev()
            .zip(wanted[front..].iter().rev())
            .take_while(|(line, wanted)| same(line, wanted))
            .count();
        let tail = old.split_off(old.len() - back);
        old.truncate(front);
        for (_, text, underlined) in &wanted[front..wanted.len() - back] {
            let text = SharedString::from((*text).to_owned());
            old.push(Line {
                start: 0,
                drawn: draw(text.clone(), underlined),
                text,
                underlined: underlined.clone(),
                top: px(0.),
            });
        }
        old.extend(tail);
        let mut top = px(0.);
        for (line, (start, ..)) in old.iter_mut().zip(&wanted) {
            line.start = *start;
            line.top = top;
            top += shape.line_height * (line.drawn.wrap_boundaries().len() + 1);
        }
        self.lines = old;
        self.height = top;
    }

    /// The lines between two heights, with their top edges.
    pub(crate) fn between(
        &self,
        from: Pixels,
        to: Pixels,
    ) -> impl Iterator<Item = (Pixels, &WrappedLine)> {
        let first = self
            .lines
            .partition_point(|line| line.top <= from)
            .saturating_sub(1);
        self.lines[first.min(self.lines.len())..]
            .iter()
            .take_while(move |line| line.top < to)
            .map(|line| (line.top, &line.drawn))
    }

    /// The caret before a byte: one point wide, as high as a row. At the end
    /// of a wrapped row it is at the start of the next one, where typing goes.
    pub(crate) fn caret(&self, byte: usize) -> Bounds<Pixels> {
        let line = self
            .lines
            .partition_point(|line| line.start <= byte)
            .checked_sub(1)
            .and_then(|index| self.lines.get(index));
        let origin = line.map_or(point(px(0.), px(0.)), |line| {
            let index = byte.min(line.end()) - line.start;
            let (row, left) = line
                .rows()
                .enumerate()
                .take_while(|(_, row)| row.bytes.start <= index)
                .last()
                .map_or((0, px(0.)), |(number, row)| (number, row.left));
            point(
                line.x(index) - left,
                line.top + self.shape.line_height * row,
            )
        });
        Bounds::new(origin, size(px(1.), self.shape.line_height))
    }

    /// One rectangle for each row that `bytes` touches. A line end inside
    /// `bytes` shows as `line_end` points after its last character.
    pub(crate) fn rects(&self, bytes: &Range<usize>, line_end: Pixels) -> Vec<Bounds<Pixels>> {
        let mut rects = Vec::new();
        for line in &self.lines {
            if line.start >= bytes.end || line.end() < bytes.start {
                continue;
            }
            let rows = line.drawn.wrap_boundaries().len();
            for (number, row) in line.rows().enumerate() {
                let from = bytes.start.saturating_sub(line.start).max(row.bytes.start);
                let to = (bytes.end - line.start).min(row.bytes.end);
                let ends = number == rows && bytes.end > line.end() && line_end > px(0.);
                if from > to || (from == to && !ends) {
                    continue;
                }
                let left = line.x(from) - row.left;
                let right = line.x(to) - row.left + if ends { line_end } else { px(0.) };
                rects.push(Bounds::new(
                    point(left, line.top + self.shape.line_height * number),
                    size(right - left, self.shape.line_height),
                ));
            }
        }
        rects
    }

    /// The byte whose left edge is nearest to a point.
    pub(crate) fn nearest(&self, at: Point<Pixels>) -> usize {
        if at.y < px(0.) {
            return 0;
        }
        let Some(last) = self.lines.last() else {
            return 0;
        };
        if at.y >= self.height {
            return last.end();
        }
        let line = self
            .lines
            .partition_point(|line| line.top <= at.y)
            .checked_sub(1)
            .and_then(|index| self.lines.get(index))
            .unwrap_or(last);
        let row = ((at.y - line.top) / self.shape.line_height) as usize;
        let index = line
            .rows()
            .nth(row)
            .map_or(line.text.len(), |row| line.nearest(&row, at.x));
        line.start + index
    }
}
