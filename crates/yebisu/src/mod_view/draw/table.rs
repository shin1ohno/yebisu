//! A table whose columns are measured: a column is never narrower than its
//! longest word, and only the widest columns wrap when the table is too wide.
use super::document::{Drawing, Layouts, MONO, looks};
use crate::{
    mod_view::markdown::{Align, Body},
    shell::style::{color, metric, weight},
};
use gpui::{
    AnyElement, App, AvailableSpace, Bounds, Element, ElementId, GlobalElementId,
    InspectorElementId, IntoElement, LayoutId, Pixels, SharedString, Size, Style, StyledText,
    TextRun, TextStyle, Window, div, fill, point, prelude::*, px, rgb, size,
};
use std::{cell::RefCell, ops::Range, rc::Rc};

/// The longest word a column makes room for, against the text size; a longer
/// one is broken.
const WORD: f32 = 20.;

struct Cell {
    piece: usize,
    text: SharedString,
    looks: Vec<super::document::Drawn>,
    heading: bool,
}

pub(super) struct Table {
    node: usize,
    columns: usize,
    align: Vec<Align>,
    cells: Vec<Cell>,
    layouts: Layouts,
}

impl Table {
    pub(super) fn new(
        drawing: &Drawing<'_>,
        first: usize,
        columns: usize,
        body: &Body,
        align: &[Align],
    ) -> Self {
        let rows = match body {
            Body::Table { rows, .. } => *rows,
            _ => 0,
        };
        let pieces = drawing.document().pieces.iter().enumerate();
        let cells = pieces.skip(first).take(columns * rows).map(|(at, piece)| {
            let selected = drawing.selected(at, piece);
            Cell {
                piece: at,
                text: piece.text.clone().into(),
                looks: looks(piece, selected),
                heading: at < first + columns,
            }
        });
        Self {
            node: drawing.index,
            columns: columns.max(1),
            align: align.to_vec(),
            cells: cells.collect(),
            layouts: drawing.layouts.clone(),
        }
    }
}

/// A shaped cell: what it needs, and what to shape it with again.
struct Shape {
    text: SharedString,
    runs: Vec<TextRun>,
    /// Its longest word and its longest line.
    word: Pixels,
    line: Pixels,
}

#[derive(Clone, Default)]
struct Grid {
    widths: Vec<Pixels>,
    heights: Vec<Pixels>,
}

pub(super) struct Shapes {
    shapes: Rc<Vec<Shape>>,
    grid: Rc<RefCell<Grid>>,
    font_size: Pixels,
    line_height: Pixels,
}

const PAD: Size<f32> = Size {
    width: metric::SMALL_INSET,
    height: metric::TIGHT_GAP,
};

fn runs(cell: &Cell, style: &TextStyle) -> Vec<TextRun> {
    let mut style = style.clone();
    if cell.heading {
        style.font_weight = weight::BOLD;
    }
    let run = |look: &super::document::Drawn| {
        let mut run = style.clone().highlight(look.style).to_run(look.range.len());
        if look.mono {
            run.font.family = MONO.into();
        }
        run
    };
    cell.looks.iter().map(run).collect()
}

/// The byte range of each word of `text`.
fn words(text: &str) -> impl Iterator<Item = Range<usize>> {
    let start = text.as_ptr() as usize;
    text.split_whitespace().map(move |word| {
        let from = word.as_ptr() as usize - start;
        from..from + word.len()
    })
}

fn shape(cell: &Cell, style: &TextStyle, font_size: Pixels, window: &Window) -> Shape {
    let runs = runs(cell, style);
    let system = window.text_system();
    let lines = system
        .shape_text(cell.text.clone(), font_size, &runs, None, None)
        .unwrap_or_default();
    let (mut word, mut line) = (px(0.), px(0.));
    for shaped in &lines {
        line = line.max(shaped.width());
        let layout = &shaped.unwrapped_layout;
        for range in words(&shaped.text) {
            word = word.max(layout.x_for_index(range.end) - layout.x_for_index(range.start));
        }
    }
    Shape {
        text: cell.text.clone(),
        runs,
        word: word.min(font_size * WORD),
        line,
    }
}

/// Shares `room` between columns that need at least `least` and want `most`:
/// each gets what it wants up to one level, so only the widest ones give.
pub(super) fn shared(least: &[Pixels], most: &[Pixels], room: Pixels) -> Vec<Pixels> {
    let at = |level: Pixels| {
        let columns = least.iter().zip(most);
        columns.map(move |(least, most)| level.min(*most).max(*least))
    };
    let total = |level: Pixels| at(level).fold(px(0.), |sum, width| sum + width);
    let widest = most.iter().copied().fold(px(0.), Pixels::max);
    if total(widest) <= room {
        return at(widest).collect();
    }
    let (mut low, mut high) = (px(0.), widest);
    for _ in 0..24 {
        let middle = (low + high) / 2.;
        if total(middle) <= room {
            low = middle;
        } else {
            high = middle;
        }
    }
    at(low).map(|width| width.floor()).collect()
}

impl Grid {
    fn of(shapes: &[Shape], columns: usize, room: AvailableSpace, table: &Metrics) -> Self {
        let pad = px(2. * PAD.width);
        let widest = |of: fn(&Shape) -> Pixels| -> Vec<Pixels> {
            let column = |column| shapes.iter().skip(column).step_by(columns);
            (0..columns)
                .map(|at| (column(at).map(of).fold(px(0.), Pixels::max) + pad).ceil())
                .collect()
        };
        let (least, most) = (widest(|shape| shape.word), widest(|shape| shape.line));
        let widths = match room {
            AvailableSpace::MinContent => least,
            AvailableSpace::MaxContent => shared(&least, &most, Pixels::MAX),
            AvailableSpace::Definite(room) => shared(&least, &most, room),
        };
        let height = |(at, shape): (usize, &Shape)| {
            let width = widths.get(at % columns).copied().unwrap_or_default() - pad;
            let lines = table.window.text_system().shape_text(
                shape.text.clone(),
                table.font_size,
                &shape.runs,
                Some(width),
                None,
            );
            let lines = lines.unwrap_or_default();
            let height = lines
                .iter()
                .map(|line| line.size(table.line_height).height)
                .fold(px(0.), |sum, line| sum + line);
            height.max(table.line_height) + px(2. * PAD.height)
        };
        let cells: Vec<Pixels> = shapes.iter().enumerate().map(height).collect();
        let heights = cells
            .chunks(columns)
            .map(|row| row.iter().copied().fold(px(0.), Pixels::max).ceil())
            .collect();
        Self { widths, heights }
    }

    fn size(&self) -> Size<Pixels> {
        let sum = |all: &[Pixels]| all.iter().fold(px(0.), |sum, one| sum + *one);
        size(sum(&self.widths), sum(&self.heights))
    }
}

struct Metrics<'a> {
    window: &'a Window,
    font_size: Pixels,
    line_height: Pixels,
}

impl IntoElement for Table {
    type Element = Self;

    fn into_element(self) -> Self {
        self
    }
}

impl Element for Table {
    type RequestLayoutState = Shapes;
    type PrepaintState = Vec<AnyElement>;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        _: &mut App,
    ) -> (LayoutId, Shapes) {
        let style = window.text_style();
        let rem = window.rem_size();
        let font_size = style.font_size.to_pixels(rem);
        // As GPUI's own text snaps it.
        let line_height = window.pixel_snap(style.line_height.to_pixels(font_size.into(), rem));
        let shapes = self.cells.iter();
        let shapes = shapes.map(|cell| shape(cell, &style, font_size, window));
        let state = Shapes {
            shapes: Rc::new(shapes.collect()),
            grid: Rc::default(),
            font_size,
            line_height,
        };
        let (shapes, grid) = (state.shapes.clone(), state.grid.clone());
        let columns = self.columns;
        let layout =
            window.request_measured_layout(Style::default(), move |known, available, window, _| {
                let room = known
                    .width
                    .map_or(available.width, AvailableSpace::Definite);
                let table = Metrics {
                    window,
                    font_size,
                    line_height,
                };
                let measured = Grid::of(&shapes, columns, room, &table);
                let size = measured.size();
                *grid.borrow_mut() = measured;
                size
            });
        (layout, state)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Shapes,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<AnyElement> {
        // The last measure may have been a probe of another width.
        let table = Metrics {
            window,
            font_size: state.font_size,
            line_height: state.line_height,
        };
        let room = AvailableSpace::Definite(bounds.size.width);
        let grid = Grid::of(&state.shapes, self.columns, room, &table);
        let mut drawn = Vec::with_capacity(self.cells.len());
        let rows = self.cells.chunks(self.columns).zip(&grid.heights);
        let mut top = bounds.top();
        for (row, (cells, height)) in rows.enumerate() {
            let mut left = bounds.left();
            for (column, (cell, width)) in cells.iter().zip(&grid.widths).enumerate() {
                let (node, piece) = (self.node, cell.piece);
                let shape = state.shapes.get(row * self.columns + column);
                let runs = shape.map(|shape| shape.runs.clone()).unwrap_or_default();
                let text = StyledText::new(cell.text.clone()).with_runs(runs);
                self.layouts
                    .borrow_mut()
                    .push((piece, text.layout().clone()));
                let mut element = div()
                    .debug_selector(move || format!("mod-text-{node}-{piece}"))
                    .w(*width)
                    .h(*height)
                    .px(px(PAD.width))
                    .py(px(PAD.height))
                    .text_size(state.font_size)
                    .line_height(state.line_height)
                    .map(|cell| match self.align.get(column) {
                        Some(Align::Center) => cell.text_center(),
                        Some(Align::End) => cell.text_right(),
                        _ => cell,
                    })
                    .child(text)
                    .into_any_element();
                let room = size(*width, *height).map(AvailableSpace::Definite);
                element.prepaint_as_root(point(left, top), room, window, cx);
                drawn.push(element);
                left += *width;
            }
            top += *height;
        }
        *state.grid.borrow_mut() = grid;
        drawn
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Shapes,
        cells: &mut Vec<AnyElement>,
        window: &mut Window,
        cx: &mut App,
    ) {
        for cell in cells {
            cell.paint(window, cx);
        }
        let grid = state.grid.borrow();
        let mut top = bounds.top();
        for (row, height) in grid.heights.iter().enumerate() {
            top += *height;
            let line = Bounds::new(
                point(bounds.left(), top - px(metric::LINE)),
                size(grid.size().width, px(metric::LINE)),
            );
            let shade = if row == 0 {
                color::SLATE
            } else {
                color::SEPARATOR
            };
            window.paint_quad(fill(line, rgb(shade)));
        }
    }
}

#[cfg(test)]
#[path = "../table_tests.rs"]
mod tests;
