//! A field for one line, to search or for a name: an `Input` with its own focus, as
//! the Hosts sheet's name field, so typed text and IME callbacks land here.
//! Candidate windows are placed from what was painted. A composition is not told
//! until it is finished.
use super::look::Look;
use crate::{
    input::Input,
    shell::{
        hosts_sheet::{FieldPaint, Ink},
        style::{metric, radius},
    },
};
use gpui::{
    Bounds, ClipboardItem, Context, ElementInputHandler, EntityInputHandler, EventEmitter,
    FocusHandle, Focusable, KeyDownEvent, Pixels, Point, Render, Role, UTF16Selection, Window,
    canvas, div, prelude::*, px, rgb,
};
use std::ops::Range;

/// Characters that fit.
const MAX_WORDS: usize = 200;

/// What the field is for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Kind {
    /// Its name in tests.
    id: &'static str,
    /// Stands in it while it is empty, and says what it is.
    hint: &'static str,
    role: Role,
}

impl Kind {
    pub(crate) const fn search(id: &'static str, hint: &'static str) -> Self {
        Self {
            id,
            hint,
            role: Role::SearchInput,
        }
    }

    pub(crate) const fn line(id: &'static str, hint: &'static str) -> Self {
        Self {
            id,
            hint,
            role: Role::TextInput,
        }
    }
}

/// The finished text is another one.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Searched(pub(crate) String);

pub(crate) struct SearchField {
    kind: Kind,
    input: Input,
    focus: FocusHandle,
    painted: FieldPaint,
    /// What was searched for last.
    said: String,
}

impl EventEmitter<Searched> for SearchField {}

impl Focusable for SearchField {
    fn focus_handle(&self, _: &gpui::App) -> FocusHandle {
        self.focus.clone()
    }
}

impl SearchField {
    pub(crate) fn new(kind: Kind, cx: &mut Context<Self>) -> Self {
        Self {
            kind,
            input: Input::default(),
            focus: cx.focus_handle(),
            painted: FieldPaint::default(),
            said: String::new(),
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.input.text.is_empty()
    }

    pub(crate) fn is_composing(&self) -> bool {
        self.input.marked.is_some()
    }

    pub(crate) fn clear(&mut self, window: &Window, cx: &mut Context<Self>) {
        self.input = Input::default();
        self.changed(window, cx);
    }

    /// Puts another text in, and tells nobody: who does it knows.
    pub(crate) fn set_text(&mut self, text: &str, window: &Window, cx: &mut Context<Self>) {
        self.input = Input::default();
        self.input.replace(None, text, false, None);
        self.said = text.to_owned();
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn changed(&mut self, window: &Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        let words = self.input.text.trim();
        if self.input.marked.is_none() && self.said != words {
            self.said = words.to_owned();
            cx.emit(Searched(self.said.clone()));
        }
        cx.notify();
    }

    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: Option<Option<Range<usize>>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // The software keyboard's Return arrives as a typed line break.
        if text.contains(['\n', '\r']) {
            window.dismiss_virtual_keyboard();
            return;
        }
        if text.chars().any(char::is_control) {
            return;
        }
        let chosen = range.as_ref().or(self.input.marked.as_ref());
        let chosen = chosen.unwrap_or(&self.input.selected);
        let start = self.input.byte(chosen.start);
        let gone = self.input.text.get(start..self.input.byte(chosen.end));
        let gone = gone.map_or(0, |gone| gone.chars().count());
        let left = MAX_WORDS.saturating_sub(self.input.text.chars().count() - gone);
        let text: String = text.chars().take(left).collect();
        let (is_marked, selected) = match marked {
            Some(selected) => (true, selected),
            None => (false, None),
        };
        self.input.replace(range, &text, is_marked, selected);
        self.changed(window, cx);
    }

    /// The character beside the caret, in UTF-16 units.
    fn beside(&self, before: bool) -> Range<usize> {
        let caret = self.input.selected.clone();
        let (head, tail) = self.input.text.split_at(self.input.byte(caret.start));
        if before {
            let width = head.chars().next_back().map_or(0, char::len_utf16);
            caret.start - width..caret.start
        } else {
            let width = tail.chars().next().map_or(0, char::len_utf16);
            caret.start..caret.start + width
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            return;
        }
        let chosen = self.input.selected.clone();
        let length = self.input.text.encode_utf16().count();
        let key = event.keystroke.key.as_str();
        match (event.keystroke.modifiers.platform, key) {
            (true, "a") => self.input.selected = 0..length,
            (true, "c" | "x") => {
                let bytes = self.input.byte(chosen.start)..self.input.byte(chosen.end);
                let text = self.input.text.get(bytes).unwrap_or_default().to_owned();
                if !text.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                    if key == "x" {
                        self.edit(Some(chosen), "", None, window, cx);
                    }
                }
            }
            (true, "v") => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    let line = text.trim().replace(char::is_control, " ");
                    self.edit(None, &line, None, window, cx);
                }
            }
            (false, "left") if chosen.is_empty() => {
                let start = self.beside(true).start;
                self.input.selected = start..start;
            }
            (false, "right") if chosen.is_empty() => {
                let end = self.beside(false).end;
                self.input.selected = end..end;
            }
            (false, "left") => self.input.selected = chosen.start..chosen.start,
            (false, "right") => self.input.selected = chosen.end..chosen.end,
            (false, "home") => self.input.selected = 0..0,
            (false, "end") => self.input.selected = length..length,
            (false, "backspace" | "delete") => {
                let gone = if chosen.is_empty() {
                    self.beside(key == "backspace")
                } else {
                    chosen
                };
                if !gone.is_empty() {
                    self.edit(Some(gone), "", None, window, cx);
                }
            }
            (false, "enter") => window.dismiss_virtual_keyboard(),
            (false, "escape") if !self.is_empty() => self.clear(window, cx),
            _ => return,
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        cx.stop_propagation();
        window.prevent_default();
    }
}

impl Render for SearchField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let look = Look::of(window);
        let is_active = self.focus.is_focused(window);
        let ink = Ink {
            text: look.text,
            muted: look.muted,
            accent: look.accent,
        };
        let (kind, entity) = (self.kind, cx.entity());
        div()
            .id(kind.id)
            .debug_selector(move || kind.id.into())
            .role(kind.role)
            .aria_label(kind.hint)
            .aria_value(self.input.text.clone())
            .track_focus(&self.focus)
            .h(px(metric::TOUCH))
            .w_full()
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(if is_active { look.accent } else { look.line }))
            .bg(rgb(look.field))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, _, window, cx| {
                this.focus.focus(window, cx);
                window.request_virtual_keyboard();
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| {
                            this.painted = FieldPaint::paint_in(
                                ink,
                                &this.input,
                                kind.hint,
                                is_active,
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
    }
}

impl EntityInputHandler for SearchField {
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
        let (head, text) = (
            self.input.text.get(..start)?,
            self.input.text.get(start..end)?,
        );
        let from = head.encode_utf16().count();
        *actual = Some(from..from + text.encode_utf16().count());
        Some(text.to_owned())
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

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let end = self.input.text.encode_utf16().count();
        self.input.selected = range.start.min(end)..range.end.clamp(range.start.min(end), end);
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.input.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.input.marked.clone()
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.input.marked = None;
        self.changed(window, cx);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, None, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, Some(selected), window, cx);
    }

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
}
