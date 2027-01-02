//! The deck's text field: the owner's own words for an answer, on several
//! lines. It has a focus handle and an `Input` of its own, as the Hosts
//! sheet's fields do, so no key or commit meant for it reaches a terminal.
//!
//! The text is shaped once a frame, and what was painted is what answers the
//! IME: its candidates open at the marked text's own line and column.
use crate::{
    input::Input,
    shell::style::{color, metric, radius, text},
};
use gpui::{prelude::*, *};
use std::ops::Range;

/// The most text an answer takes; the helper cuts at the same size.
pub(crate) const MAX_BYTES: usize = 64 * 1024;
const LINE_HEIGHT: f32 = 20.;
/// Lines shown before the field scrolls.
const MAX_LINES: usize = 8;
const PADDING: f32 = 10.;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldEvent {
    /// Command and Return: send the text.
    Submit,
    /// Escape: the keys go back to the card.
    Leave,
}

/// One row as drawn: its bytes of the text.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    /// The shaped line it is a part of, and that line's first byte.
    line: usize,
    line_start: usize,
    bytes: Range<usize>,
}

/// The last frame's text and where it stood.
struct Painted {
    text: String,
    lines: Vec<WrappedLine>,
    rows: Vec<Row>,
    /// The first row's top left, above the field's own when scrolled.
    origin: Point<Pixels>,
}

impl Painted {
    fn x(&self, row: &Row, byte: usize) -> Pixels {
        let Some(line) = self.lines.get(row.line) else {
            return px(0.);
        };
        let at = |byte: usize| line.unwrapped_layout.x_for_index(byte - row.line_start);
        at(byte.clamp(row.bytes.start, row.bytes.end)) - at(row.bytes.start)
    }

    /// The row where text that starts at `byte` is drawn: at a wrapped row's
    /// first byte that row, not the end of the one before.
    fn row_of(&self, byte: usize) -> usize {
        self.rows
            .iter()
            .rposition(|row| row.bytes.start <= byte)
            .unwrap_or(0)
    }

    /// The row a caret at `byte` stands in.
    fn caret_row(&self, byte: usize) -> usize {
        self.rows
            .iter()
            .position(|row| byte <= row.bytes.end)
            .unwrap_or(self.rows.len().saturating_sub(1))
    }

    fn rect(&self, index: usize, from: usize, to: usize) -> Option<Bounds<Pixels>> {
        let row = self.rows.get(index)?;
        let (left, right) = (self.x(row, from), self.x(row, to));
        Some(Bounds::new(
            self.origin + point(left, px(index as f32 * LINE_HEIGHT)),
            size((right - left).max(px(1.)), px(LINE_HEIGHT)),
        ))
    }

    /// The byte of the text at `position`.
    fn byte_at(&self, position: Point<Pixels>) -> usize {
        // What is drawn then are the words of the empty field, not the text.
        if self.text.is_empty() {
            return 0;
        }
        let at = position - self.origin;
        let index = (f32::from(at.y) / LINE_HEIGHT).max(0.) as usize;
        let Some(row) = self.rows.get(index.min(self.rows.len().saturating_sub(1))) else {
            return 0;
        };
        let Some(line) = self.lines.get(row.line) else {
            return 0;
        };
        let start = line
            .unwrapped_layout
            .x_for_index(row.bytes.start - row.line_start);
        let byte = line.unwrapped_layout.closest_index_for_x(at.x + start) + row.line_start;
        byte.clamp(row.bytes.start, row.bytes.end)
    }
}

pub(crate) struct AnswerField {
    input: Input,
    focus: FocusHandle,
    /// What the empty field says.
    placeholder: String,
    /// The width the last frame wrapped at.
    width: Option<Pixels>,
    painted: Option<Painted>,
}

impl EventEmitter<FieldEvent> for AnswerField {}

impl AnswerField {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            input: Input::default(),
            focus: cx.focus_handle(),
            placeholder: String::new(),
            width: None,
            painted: None,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn text(&self) -> &str {
        &self.input.text
    }

    /// An IME holds text that is not committed yet.
    pub(crate) fn composing(&self) -> bool {
        self.input.marked.is_some()
    }

    /// What an IME composes is text as it stands.
    pub(crate) fn end_composing(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.input.marked.take().is_some() {
            window.notify_text_input_changed(&self.focus);
            cx.notify();
        }
    }

    /// Other words, with the caret at their end.
    pub(crate) fn set(&mut self, text: String, cx: &mut Context<Self>) {
        let end = text.encode_utf16().count();
        self.input = Input::default();
        self.input.text = text;
        self.input.selected = end..end;
        self.painted = None;
        cx.notify();
    }

    pub(crate) fn set_placeholder(&mut self, placeholder: String, cx: &mut Context<Self>) {
        if self.placeholder != placeholder {
            self.placeholder = placeholder;
            cx.notify();
        }
    }

    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let control = |ch: char| ch.is_control() && !matches!(ch, '\n' | '\t');
        if !self.focus.is_focused(window) || text.chars().any(control) {
            return;
        }
        let chosen = range
            .as_ref()
            .or(self.input.marked.as_ref())
            .unwrap_or(&self.input.selected);
        let start = self.input.byte(chosen.start);
        let end = self.input.byte(chosen.end.max(chosen.start));
        if self.input.text.len() - (end - start) + text.len() > MAX_BYTES {
            return;
        }
        self.input.replace(range, text, marked, selected);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn selected_text(&self) -> &str {
        let range = &self.input.selected;
        &self.input.text[self.input.byte(range.start)..self.input.byte(range.end)]
    }

    fn utf16(&self, byte: usize) -> usize {
        let before = self.input.text.char_indices();
        let before = before.take_while(|(at, _)| *at < byte);
        before.map(|(_, ch)| ch.len_utf16()).sum()
    }

    /// The caret one row up or down, at the same place across.
    fn caret_moved(&self, down: bool) -> Option<usize> {
        let painted = self
            .painted
            .as_ref()
            .filter(|p| p.text == self.input.text)?;
        let byte = self.input.byte(self.input.selected.end);
        let row = painted.caret_row(byte);
        let to = if down { row + 1 } else { row.checked_sub(1)? };
        let x = painted.x(painted.rows.get(row)?, byte);
        painted.rows.get(to)?;
        let target = painted.origin + point(x, px((to as f32 + 0.5) * LINE_HEIGHT));
        Some(self.utf16(painted.byte_at(target)))
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Every key belongs to the IME while it composes.
        if !self.focus.is_focused(window) || self.composing() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let modifiers = event.keystroke.modifiers;
        let mut range = self.input.selected.clone();
        let all = self.input.text.encode_utf16().count();
        match (modifiers.platform, key) {
            (true, "enter") => {
                if !event.is_held {
                    cx.emit(FieldEvent::Submit);
                }
            }
            (false, "enter") => self.edit(None, "\n", false, None, window, cx),
            (false, "escape") => cx.emit(FieldEvent::Leave),
            (true, "a") => self.input.selected = 0..all,
            (true, "c" | "x") => {
                if !range.is_empty() {
                    let text = self.selected_text().to_owned();
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    if key == "x" {
                        self.edit(Some(range), "", false, None, window, cx);
                    }
                }
            }
            (true, "v") => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let text = text.replace("\r\n", "\n");
                    self.edit(None, &text, false, None, window, cx);
                }
            }
            (false, "up" | "down") => {
                let to = self.caret_moved(key == "down").unwrap_or(match key {
                    "up" => 0,
                    _ => all,
                });
                self.input.selected = to..to;
            }
            (true, "left") | (false, "home") => self.input.selected = 0..0,
            (true, "right") | (false, "end") => self.input.selected = all..all,
            (false, "backspace" | "delete" | "left" | "right") => {
                let before = self.input.text[..self.input.byte(range.start)]
                    .chars()
                    .next_back()
                    .map_or(0, char::len_utf16);
                let after = self.input.text[self.input.byte(range.end)..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf16);
                if range.is_empty() {
                    if matches!(key, "left" | "backspace") {
                        range.start -= before;
                    } else {
                        range.end += after;
                    }
                }
                match key {
                    "left" => self.input.selected = range.start..range.start,
                    "right" => self.input.selected = range.end..range.end,
                    _ if !range.is_empty() => self.edit(Some(range), "", false, None, window, cx),
                    _ => {}
                }
            }
            _ => return,
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        cx.stop_propagation();
        window.prevent_default();
    }

    /// The text (or what the empty field says) wrapped at `width`.
    fn shape(&self, width: Pixels, window: &Window) -> (Vec<WrappedLine>, Vec<Row>) {
        let (label, ink) = if self.input.text.is_empty() {
            (self.placeholder.clone(), color::MUTED)
        } else {
            (self.input.text.clone(), color::TEXT)
        };
        let font = window.text_style().font();
        let marked = self
            .input
            .marked
            .as_ref()
            .map(|range| self.input.byte(range.start)..self.input.byte(range.end))
            .unwrap_or_default();
        let runs = [
            (marked.start, false),
            (marked.len(), true),
            (label.len() - marked.end, false),
        ]
        .into_iter()
        .filter(|(len, _)| *len > 0)
        .map(|(len, marked)| TextRun {
            len,
            font: font.clone(),
            color: rgb(ink).into(),
            background_color: None,
            underline: marked.then(|| UnderlineStyle {
                thickness: px(1.),
                color: Some(rgb(color::ACCENT).into()),
                wavy: false,
            }),
            strikethrough: None,
        })
        .collect::<Vec<_>>();
        let lines = window
            .text_system()
            .shape_text(
                label.into(),
                crate::shell::text_size::drawn(text::NAME),
                &runs,
                Some(width),
                None,
            )
            .map(|lines| lines.into_iter().collect::<Vec<_>>())
            .unwrap_or_default();
        let rows = rows(&lines);
        (lines, rows)
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let (lines, rows) = self.shape(bounds.size.width, window);
        let empty = self.input.text.is_empty();
        let caret = if empty {
            0
        } else {
            self.input.byte(self.input.selected.end)
        };
        let mut painted = Painted {
            text: self.input.text.clone(),
            lines,
            rows,
            origin: bounds.origin,
        };
        // The caret's row stays in view.
        let shown = (f32::from(bounds.size.height) / LINE_HEIGHT).max(1.) as usize;
        let row = painted.caret_row(caret);
        let above = (row + 1).saturating_sub(shown);
        painted.origin.y -= px(above as f32 * LINE_HEIGHT);
        let focused = self.focus.is_focused(window);
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            if focused && !empty {
                let start = self.input.byte(self.input.selected.start);
                for (index, row) in painted.rows.iter().enumerate() {
                    let (from, to) = (start.max(row.bytes.start), caret.min(row.bytes.end));
                    if from < to
                        && let Some(rect) = painted.rect(index, from, to)
                    {
                        let selection = Rgba::from(crate::shell::style::tint::SELECTION);
                        window.paint_quad(fill(rect, selection));
                    }
                }
            }
            let mut top = painted.origin;
            for line in &painted.lines {
                let _ = line.paint(top, px(LINE_HEIGHT), TextAlign::Left, None, window, cx);
                top.y += px(LINE_HEIGHT * (line.wrap_boundaries.len() + 1) as f32);
            }
            if focused && let Some(mut rect) = painted.rect(row, caret, caret) {
                rect.size.width = px(1.5);
                window.paint_quad(fill(rect, rgb(color::ACCENT)));
            }
        });
        self.painted = Some(painted);
        if self.width != Some(bounds.size.width) {
            // The height follows the wrapping: one more frame at this width.
            // A notify inside a draw asks for none, so it waits for the end.
            self.width = Some(bounds.size.width);
            cx.defer_in(window, |_, _, cx| cx.notify());
        }
    }

    /// What was painted, unless the text changed since: the next frame
    /// answers.
    fn current(&self) -> Option<&Painted> {
        self.painted
            .as_ref()
            .filter(|painted| painted.text == self.input.text)
    }
}

/// The rows of shaped lines: a line break and a wrap each start one.
fn rows(lines: &[WrappedLine]) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut line_start = 0;
    for (index, line) in lines.iter().enumerate() {
        let mut from = 0;
        let wraps = line.wrap_boundaries.iter().filter_map(|boundary| {
            let run = line.unwrapped_layout.runs.get(boundary.run_ix)?;
            Some(run.glyphs.get(boundary.glyph_ix)?.index)
        });
        for to in wraps.chain([line.len()]) {
            rows.push(Row {
                line: index,
                line_start,
                bytes: line_start + from..line_start + to,
            });
            from = to;
        }
        line_start += line.len() + 1;
    }
    rows
}

impl Render for AnswerField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let count = match self.width {
            Some(width) => self.shape(width, window).1.len(),
            None => 1,
        };
        let focused = self.focus.is_focused(window);
        let height = count.clamp(1, MAX_LINES) as f32 * LINE_HEIGHT;
        div()
            .id("answer-deck-field")
            .debug_selector(|| "answer-deck-field".into())
            .role(Role::TextInput)
            .aria_label(self.placeholder.clone())
            .track_focus(&self.focus)
            .w_full()
            .min_h(px(metric::TOUCH))
            .p(px(PADDING))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(if focused { color::ACCENT } else { color::SLATE }))
            .bg(rgb(color::BACKGROUND))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event: &MouseDownEvent, window, cx| {
                    this.focus.focus(window, cx);
                    window.request_virtual_keyboard();
                    if !this.composing()
                        && let Some(byte) = this.current().map(|p| p.byte_at(event.position))
                    {
                        let at = this.utf16(byte);
                        this.input.selected = at..at;
                        window.notify_text_selection_changed(&this.focus);
                    }
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| this.paint(bounds, window, cx));
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .w_full()
                .h(px(height)),
            )
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::DECK_FIELD,
                "Your own words",
            ))
    }
}

impl EntityInputHandler for AnswerField {
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.focus.is_focused(window)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let start = self.input.byte(range.start);
        let end = self.input.byte(range.end.max(range.start));
        *actual = Some(self.utf16(start)..self.utf16(end));
        Some(self.input.text[start..end].to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.input.selected.clone(),
            reversed: false,
        })
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.input.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.input.marked.clone()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.input.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A line break that arrives as text was dictated or pasted: a Return
        // is a key (`key`). It is a line break and never sends. Alone in the
        // middle of a composition it would take the place of its words.
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        if text == "\n" && self.composing() {
            return;
        }
        self.edit(range, &text, false, None, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, true, selected, window, cx);
    }

    /// Where the first row of `range` is drawn, as UIKit's
    /// `firstRectForRange:` asks.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let painted = self.current()?;
        let start = self.input.byte(range.start);
        let end = self.input.byte(range.end.max(range.start));
        if start == end {
            return painted.rect(painted.caret_row(start), start, start);
        }
        let row = painted.row_of(start);
        let end = end.min(painted.rows.get(row)?.bytes.end);
        painted.rect(row, start, end)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let byte = self.current()?.byte_at(point);
        Some(self.utf16(byte))
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window) {
            let start = self.input.byte(range.start);
            let end = self.input.byte(range.end.max(range.start));
            self.input.selected = self.utf16(start)..self.utf16(end);
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }
}

#[cfg(test)]
#[path = "field_tests.rs"]
mod tests;
