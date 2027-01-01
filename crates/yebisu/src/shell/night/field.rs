//! The search field: one line of free text with Japanese input. A copy of the
//! Add host sheet's Name field with what a search needs: it tells its owner of
//! every change, the text still being converted included, and Return, Escape
//! and the up and down arrows are the owner's.
use crate::{
    input::Input,
    shell::{
        hosts_sheet::{FieldPaint, select_in_field},
        style::{color, metric, radius},
    },
};
use gpui::{prelude::*, *};
use std::ops::Range;

pub(crate) const PLACEHOLDER: &str = "Search every terminal";
/// No phrase a person looks for is longer, and the search reads all of it.
pub(crate) const MAX_QUERY_BYTES: usize = 1024;
/// The field's height, a full touch target.
pub(crate) const HEIGHT: f32 = metric::TOUCH;

/// What the field tells the search screen.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum QueryEvent {
    Changed,
    Submit,
    Close,
    Up,
    Down,
}

pub(crate) struct QueryField {
    input: Input,
    focus: FocusHandle,
    pub(crate) painted: FieldPaint,
}

impl EventEmitter<QueryEvent> for QueryField {}

impl QueryField {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        Self {
            input: Input::default(),
            focus: cx.focus_handle(),
            painted: FieldPaint::default(),
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn text(&self) -> &str {
        &self.input.text
    }

    /// What to look for now. While a word is being converted that is the word
    /// as it stands, without the letters that are not kana yet: `にほn` finds
    /// what `にほ` finds.
    pub(crate) fn query(&self) -> String {
        let text = &self.input.text;
        let Some(marked) = &self.input.marked else {
            return text.trim().to_owned();
        };
        let start = self.input.byte(marked.start);
        let end = self.input.byte(marked.end.max(marked.start));
        let composing = &text[start..end];
        let settled = composing.trim_end_matches(
            |c: char| matches!(c, 'a'..='z' | 'A'..='Z' | 'ａ'..='ｚ' | 'Ａ'..='Ｚ'),
        );
        // All letters is another language's input, or the very first key.
        let composing = if settled.is_empty() {
            composing
        } else {
            settled
        };
        format!("{}{composing}{}", &text[..start], &text[end..])
            .trim()
            .to_owned()
    }

    /// A word is being converted.
    pub(crate) fn composes(&self) -> bool {
        self.input.marked.is_some()
    }

    /// Something else takes the keys: the word stays as it stands.
    pub(crate) fn settle(&mut self, cx: &mut Context<Self>) {
        if self.input.marked.take().is_some() {
            cx.emit(QueryEvent::Changed);
            cx.notify();
        }
    }

    pub(crate) fn set_text(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.input.set_text(one_line(text));
        window.notify_text_input_changed(&self.focus);
        cx.emit(QueryEvent::Changed);
        cx.notify();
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
        if !self.focus.is_focused(window) {
            return;
        }
        // The software keyboard's Return arrives as a typed line break.
        if !marked && matches!(text, "\n" | "\r" | "\r\n") {
            cx.emit(QueryEvent::Submit);
            return;
        }
        let text = one_line(text);
        let chosen = range
            .as_ref()
            .or(self.input.marked.as_ref())
            .unwrap_or(&self.input.selected);
        let start = self.input.byte(chosen.start);
        let end = self.input.byte(chosen.end.max(chosen.start));
        if self.input.text.len() - (end - start) + text.len() > MAX_QUERY_BYTES {
            return;
        }
        self.input.replace(range, &text, marked, selected);
        window.notify_text_input_changed(&self.focus);
        cx.emit(QueryEvent::Changed);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Every key belongs to the input method while it converts: Return
        // accepts a candidate, the arrows choose one, Escape drops it.
        if !self.focus.is_focused(window) || self.input.marked.is_some() {
            return;
        }
        let key = event.keystroke.key.as_str();
        let platform = event.keystroke.modifiers.platform;
        let mut range = self.input.selected.clone();
        match (platform, key) {
            (false, "enter") => cx.emit(QueryEvent::Submit),
            (false, "escape") if !event.is_held => cx.emit(QueryEvent::Close),
            (false, "up") => cx.emit(QueryEvent::Up),
            (false, "down") => cx.emit(QueryEvent::Down),
            (true, "a") => self.input.selected = 0..self.input.text.encode_utf16().count(),
            (true, "c" | "x") => {
                if !range.is_empty() {
                    let text =
                        &self.input.text[self.input.byte(range.start)..self.input.byte(range.end)];
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    if key == "x" {
                        self.edit(Some(range), "", false, None, window, cx);
                    }
                }
            }
            (true, "v") => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.edit(None, text.trim(), false, None, window, cx);
                }
            }
            (true, "backspace") => {
                self.edit(Some(0..range.end), "", false, None, window, cx);
            }
            (true, "left") => self.input.selected = 0..0,
            (true, "right") => {
                let end = self.input.text.encode_utf16().count();
                self.input.selected = end..end;
            }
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

    /// Gives the field the keys and asks for the software keyboard.
    pub(crate) fn take_keys(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        window.request_virtual_keyboard();
    }
}

/// Text from the clipboard or an input method on the field's one line.
fn one_line(text: &str) -> String {
    text.chars()
        .filter_map(|c| match c {
            '\t' | '\n' | '\r' => Some(' '),
            c if super::words::acts(c) => None,
            c => Some(c),
        })
        .collect()
}

impl Render for QueryField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let active = self.focus.is_focused(window);
        div()
            .id("night-query")
            .debug_selector(|| "night-query".into())
            .track_focus(&self.focus)
            .h(px(HEIGHT))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(if active { color::ACCENT } else { color::SLATE }))
            .bg(rgb(color::BACKGROUND))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, _, window, cx| this.take_keys(window, cx)))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| {
                            let active = this.focus.is_focused(window);
                            this.painted = FieldPaint::paint(
                                &this.input,
                                PLACEHOLDER,
                                active,
                                bounds,
                                window,
                                cx,
                            );
                        });
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .size_full(),
            )
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SEARCH_FIELD,
                PLACEHOLDER,
            ))
    }
}

impl EntityInputHandler for QueryField {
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
        *actual = Some(
            self.input.text[..start].encode_utf16().count()
                ..self.input.text[..end].encode_utf16().count(),
        );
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
        if self.input.marked.take().is_some() {
            // The letters that were left out while composing count from now on.
            cx.emit(QueryEvent::Changed);
        }
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, false, None, window, cx);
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

    /// Where the candidate window goes: the line as it was painted.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        self.painted.bounds_for_range(&self.input, range)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.painted.index_for_point(&self.input, point)
    }

    /// UIKit's selection without a hardware keyboard.
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.focus.is_focused(window) && select_in_field(&mut self.input, range) {
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }
}
