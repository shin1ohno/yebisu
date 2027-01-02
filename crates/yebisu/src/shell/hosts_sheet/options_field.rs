//! U1: the SSH options field of the Add host and Edit host sheets (plan
//! 3.9), under Host. It only holds the text; the sheet parses it on every
//! frame (`options_summary`) and feeds `AddHostFlow::sync_options`, which
//! may refuse an edit (a job runs, or the host is trusted): the sheet then
//! puts the flow's text back.
//!
//! E2b: the Edit host sheet's ET destination is the same field with its
//! own identifiers, placeholder and length (`options_et.rs`). So are the
//! three fields of the key editor (Settings › Key bar), which reads them when
//! a key is saved.
use super::field_paint::{FieldPaint, border};
use crate::{
    hosts::ssh_options::MAX_OPTIONS_BYTES,
    input::{Input, LineEdit},
    shell::style::{color, metric, radius},
};
use gpui::{prelude::*, *};
use std::ops::Range;

pub(super) const PLACEHOLDER: &str = "-J user@jump";
pub(super) const ET_PLACEHOLDER: &str = "host.tailnet-name.ts.net";

/// Which of the sheet's one-line fields this is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldKind {
    SshOptions,
    EtDestination,
    /// The key editor's label, name and text.
    KeyLabel,
    KeyName,
    KeyText,
    /// The variables of a host (`options_env.rs`).
    Variables,
    /// A field of the prompt sheet (`prompt_sheet.rs`): its id and its
    /// placeholder.
    Prompt(&'static str, &'static str),
}

/// The most a prompt's field takes.
const PROMPT_BYTES: usize = 1024;

impl FieldKind {
    const fn is_key_editors(self) -> bool {
        matches!(self, Self::KeyLabel | Self::KeyName | Self::KeyText)
    }

    const fn id(self) -> &'static str {
        match self {
            Self::SshOptions => "host-options-field",
            Self::EtDestination => "host-et-destination",
            Self::KeyLabel => "key-editor-label",
            Self::KeyName => "key-editor-name",
            Self::KeyText => "key-editor-text-field",
            Self::Variables => "host-variables",
            Self::Prompt(id, _) => id,
        }
    }

    const fn placeholder(self) -> &'static str {
        match self {
            Self::SshOptions => PLACEHOLDER,
            Self::EtDestination => ET_PLACEHOLDER,
            Self::KeyLabel => "At most 8 characters",
            Self::KeyName => "",
            Self::KeyText => "git status",
            Self::Variables => "NAME=value",
            Self::Prompt(_, placeholder) => placeholder,
        }
    }

    fn qa_mark(self) -> Option<AnyElement> {
        match self {
            Self::SshOptions => {
                crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_OPTIONS_FIELD, "SSH options")
            }
            Self::EtDestination => {
                crate::qa_ax::mark(crate::qa_ax::ids::HOSTS_ET_DESTINATION, "ET destination")
            }
            Self::KeyLabel => {
                crate::qa_ax::mark(crate::qa_ax::ids::SETTINGS_KEY_BAR_LABEL, "Key label")
            }
            Self::KeyText => {
                crate::qa_ax::mark(crate::qa_ax::ids::SETTINGS_KEY_BAR_TEXT, "Key text")
            }
            Self::KeyName => None,
            Self::Variables | Self::Prompt(..) => None,
        }
    }

    /// The field takes a little more than the parser reads, so a too-long
    /// text shows its reason instead of stopping the keyboard.
    const fn max_bytes(self) -> usize {
        match self {
            Self::SshOptions => 2 * MAX_OPTIONS_BYTES,
            Self::EtDestination => 2 * crate::et::destination::MAX_DESTINATION_BYTES,
            Self::KeyLabel | Self::KeyName => 512,
            Self::KeyText => 8192,
            Self::Variables => crate::host_env::MOST_BYTES,
            Self::Prompt(..) => PROMPT_BYTES,
        }
    }
}

pub(crate) struct OptionsField {
    input: Input,
    focus: FocusHandle,
    enabled: bool,
    kind: FieldKind,
    /// A pasted text with line breaks, for an owner that takes one.
    lines: Option<String>,
    pub(super) painted: FieldPaint,
}

impl OptionsField {
    pub(super) fn new(text: String, cx: &mut Context<Self>) -> Self {
        Self::of(FieldKind::SshOptions, text, cx)
    }

    pub(crate) fn of(kind: FieldKind, text: String, cx: &mut Context<Self>) -> Self {
        let mut input = Input::default();
        input.set_text(text);
        Self {
            input,
            focus: cx.focus_handle(),
            enabled: true,
            kind,
            lines: None,
            painted: FieldPaint::default(),
        }
    }

    pub(crate) fn text(&self) -> &str {
        &self.input.text
    }

    /// The text with line breaks that was pasted, once.
    pub(crate) fn take_lines(&mut self) -> Option<String> {
        self.lines.take()
    }

    /// Puts `text` back (an edit the flow refused); no notify, the sheet
    /// draws this frame anyway.
    pub(crate) fn set_text(&mut self, text: String) {
        if self.input.text != text {
            self.input.set_text(text);
        }
    }

    /// Text the input method has not committed yet is in the field.
    pub(in crate::shell) fn composing(&self) -> bool {
        self.input.marked.is_some()
    }

    pub(in crate::shell) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(crate) fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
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
        if !self.accepts_text_input(window, cx) {
            return;
        }
        if text.chars().any(char::is_control) {
            let lines = text.contains(['\n', '\r']) && !text.trim().is_empty();
            if self.kind == FieldKind::KeyText && lines && text.len() <= self.kind.max_bytes() {
                self.lines = Some(text.to_owned());
                cx.notify();
            }
            return;
        }
        let chosen = range
            .as_ref()
            .or(self.input.marked.as_ref())
            .unwrap_or(&self.input.selected);
        let start = self.input.byte(chosen.start);
        let end = self.input.byte(chosen.end.max(chosen.start));
        if self.input.text.len() - (end - start) + text.len() > self.kind.max_bytes() {
            return;
        }
        self.input.replace(range, text, marked, selected);
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_text_input(window, cx) || self.input.marked.is_some() {
            return;
        }
        if let Some(edit) = self.input.line_edit(&event.keystroke) {
            match edit {
                LineEdit::Caret(at) => self.input.selected = at..at,
                LineEdit::Delete(range) if range.is_empty() => {}
                LineEdit::Delete(range) => self.edit(Some(range), "", false, None, window, cx),
            }
            window.notify_text_input_changed(&self.focus);
            cx.notify();
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        let key = event.keystroke.key.as_str();
        let platform = event.keystroke.modifiers.platform;
        let mut range = self.input.selected.clone();
        match (platform, key) {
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
                    self.edit(None, &text, false, None, window, cx);
                }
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
            // The key editor's: it closes, also for a hardware keyboard.
            (false, "escape") if self.kind.is_key_editors() => return,
            (false, "enter" | "escape") => window.dismiss_virtual_keyboard(),
            _ => return,
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        cx.stop_propagation();
        window.prevent_default();
    }

    /// The field takes typed text: it has the focus and no job runs.
    pub(crate) fn active(&self, window: &Window) -> bool {
        self.enabled && self.focused(window)
    }

    /// The field holds the window focus, whether or not it takes text now.
    pub(super) fn focused(&self, window: &Window) -> bool {
        self.focus.is_focused(window)
    }
}

impl Render for OptionsField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let kind = self.kind;
        div()
            .id(kind.id())
            .debug_selector(move || kind.id().into())
            .track_focus(&self.focus)
            .h(px(super::view::HOST_CONTROL_HEIGHT))
            .px(px(metric::INSET))
            .rounded(radius::of(radius::CONTROL))
            .border_1()
            .border_color(rgb(border(self.active(window))))
            .bg(rgb(color::BACKGROUND))
            .overflow_hidden()
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.enabled {
                    this.focus.focus(window, cx);
                    window.request_virtual_keyboard();
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| {
                            let active = this.active(window);
                            this.painted = FieldPaint::paint(
                                &this.input,
                                kind.placeholder(),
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
            .children(kind.qa_mark())
    }
}

impl EntityInputHandler for OptionsField {
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.active(window)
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

    /// UIKit's selection without a hardware keyboard (`field_selection`).
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active(window) && super::field_selection::select(&mut self.input, range) {
            window.notify_text_selection_changed(&self.focus);
            cx.notify();
        }
    }
}
