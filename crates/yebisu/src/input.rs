//! UTF-16 input boundary for the P0 smoke field; no terminal commands are sent.
#[cfg(any(target_os = "ios", test))]
use crate::app::Smoke;
#[cfg(any(target_os = "ios", test))]
use gpui::{Bounds, Context, EntityInputHandler, Pixels, Point, UTF16Selection, Window};
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Input {
    pub(crate) text: String,
    pub(crate) marked: Option<Range<usize>>,
    pub(crate) selected: Range<usize>,
}

impl Input {
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn set_text(&mut self, text: String) {
        let end = text.encode_utf16().count();
        self.text = text;
        self.marked = None;
        self.selected = end..end;
    }

    pub(crate) fn byte(&self, utf16: usize) -> usize {
        let mut count = 0;
        for (index, ch) in self.text.char_indices() {
            if count >= utf16 {
                return index;
            }
            count += ch.len_utf16();
        }
        self.text.len()
    }
    pub(crate) fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
    ) {
        let range = range
            .or(self.marked.clone())
            .unwrap_or(self.selected.clone());
        let start = self.byte(range.start);
        let end = self.byte(range.end.max(range.start));
        self.text.replace_range(start..end, text);
        let start = self.text[..start].encode_utf16().count();
        let len = text.encode_utf16().count();
        self.marked = (marked && len > 0).then_some(start..start + len);
        self.selected = selected
            .map(|r| start + r.start.min(len)..start + r.end.max(r.start).min(len))
            .unwrap_or(start + len..start + len);
        self.selected = self.text[..self.byte(self.selected.start)]
            .encode_utf16()
            .count()
            ..self.text[..self.byte(self.selected.end)]
                .encode_utf16()
                .count();
    }
}

/// What a Control chord does to the line a field's caret is in.
#[cfg(any(target_os = "ios", test))]
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum LineEdit {
    /// The caret goes here.
    Caret(usize),
    /// This range goes; empty at the end of the text the chord points to.
    Delete(Range<usize>),
}

#[cfg(any(target_os = "ios", test))]
impl Input {
    /// The line editing chords of shells and Apple's text views, for every
    /// field yebisu draws: Control-A E B F move, Control-H D W U K delete.
    /// `None` for any other key and while the input method composes. UTF-16.
    pub(crate) fn line_edit(&self, key: &gpui::Keystroke) -> Option<LineEdit> {
        let modifiers = key.modifiers;
        if !modifiers.control || modifiers.number_of_modifiers() != 1 || self.marked.is_some() {
            return None;
        }
        let selected = &self.selected;
        let before = &self.text[..self.byte(selected.start)];
        let after = &self.text[self.byte(selected.end.max(selected.start))..];
        let units = |text: &str| text.encode_utf16().count();
        let line_start = units(&before[..before.rfind('\n').map_or(0, |at| at + 1)]);
        let previous = before.chars().next_back().map_or(0, char::len_utf16);
        let next = after.chars().next().map_or(0, char::len_utf16);
        let line_end = selected.end + units(after.split('\n').next().unwrap_or_default());
        let delete = |range: Range<usize>| {
            Some(LineEdit::Delete(if selected.is_empty() {
                range
            } else {
                selected.clone()
            }))
        };
        match key.key.as_str() {
            "a" => Some(LineEdit::Caret(line_start)),
            "e" => Some(LineEdit::Caret(line_end)),
            "b" if selected.is_empty() => {
                Some(LineEdit::Caret(selected.start.saturating_sub(previous)))
            }
            "f" if selected.is_empty() => Some(LineEdit::Caret(selected.end + next)),
            "b" => Some(LineEdit::Caret(selected.start)),
            "f" => Some(LineEdit::Caret(selected.end)),
            "h" => delete(selected.start.saturating_sub(previous)..selected.start),
            "d" => delete(selected.end..selected.end + next),
            "w" => {
                let word = before.trim_end();
                let start = word
                    .char_indices()
                    .rev()
                    .find(|(_, c)| c.is_whitespace())
                    .map_or(0, |(at, c)| at + c.len_utf8());
                delete(units(&before[..start])..selected.start)
            }
            "u" => delete(line_start..selected.start),
            // At a line's end, the break after it, as in a shell's editor.
            "k" if line_end == selected.end => delete(selected.end..selected.end + next),
            "k" => delete(selected.end..line_end),
            _ => None,
        }
    }
}

#[cfg(any(target_os = "ios", test))]
impl Smoke {
    pub(crate) fn active_focus(&self) -> &gpui::FocusHandle {
        if self.terminal_owns_text_input() {
            &self.terminal_focus
        } else {
            &self.focus
        }
    }
    fn active_input(&self) -> &Input {
        if self.terminal_owns_text_input() {
            &self.terminal.input.composition
        } else if self.smoke_mode {
            &self.input
        } else {
            &self.setup_input
        }
    }
    /// The Add host sheet's Host field as drawn, while it shows `setup_input`.
    fn host_field(&self) -> Option<&crate::shell::hosts_sheet::FieldPaint> {
        let sheet = &self.shell.hosts_sheet;
        (!self.smoke_mode && sheet.add.is_some()).then_some(&sheet.host_field)
    }
    fn active_input_mut(&mut self) -> &mut Input {
        if self.terminal_owns_text_input() {
            &mut self.terminal.input.composition
        } else if self.smoke_mode {
            &mut self.input
        } else {
            &mut self.setup_input
        }
    }
}

#[cfg(any(target_os = "ios", test))]
impl EntityInputHandler for Smoke {
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        let terminal_owns = self.terminal_owns_text_input();
        let find = self.find.is_some() || self.find_handoff.paused;
        let focused = self.active_focus().is_focused(window);
        let destination = self.terminal.input.accepts(focused, false);
        if !self.settings_modal && terminal_owns && !find && focused && !destination {
            self.terminal.input.report_drop(&self.observation);
        }
        // SH1-420 (option A1): a frame pending on a live connection keeps the
        // text input view, so the keyboard does not close and reopen. Never
        // while a discard fence or a tap hold exists, whose end of UIKit's
        // session P8 and F11 rely on, nor while the app is suspended.
        let hold = crate::terminal_input::frame_pending(&self.terminal.live)
            && !self.terminal.input.requires_gesture()
            && self.terminal.input.held_until_tap().is_none()
            && !self.terminal.reconnect.suspended;
        let gate = crate::text_gate::Gate::decide(crate::text_gate::Facts {
            settings_modal: self.settings_modal,
            terminal_owns,
            find,
            focused,
            destination,
            hold,
            navigating: self.terminal.navigating.is_some(),
            palette: self.actions.palette.is_open(),
            shortcuts: false,
            sheet_ready: self.smoke_mode || !self.setup.busy,
        });
        self.text_gate.note(gate);
        gate.takes_text()
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        if self.settings_modal {
            *actual = None;
            return None;
        }
        let start = self.active_input().byte(range.start);
        let end = self.active_input().byte(range.end.max(range.start));
        *actual = Some(
            self.active_input().text[..start].encode_utf16().count()
                ..self.active_input().text[..end].encode_utf16().count(),
        );
        Some(self.active_input().text[start..end].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if self.settings_modal {
            return None;
        }
        Some(UTF16Selection {
            range: self.active_input().selected.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        if self.settings_modal {
            return None;
        }
        self.active_input().marked.clone()
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_modal
            || (self.terminal_owns_text_input()
                && (self.find.is_some() || self.find_handoff.paused))
        {
            return;
        }
        self.input_transition(|this| {
            if this.terminal_owns_text_input() {
                this.terminal.input.discard();
            } else {
                this.active_input_mut().marked = None;
            }
            window.notify_text_input_changed(this.active_focus());
            cx.notify();
        })
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_modal || !self.active_focus().is_focused(window) {
            return;
        }
        if self.terminal_owns_text_input() {
            if self.find.is_some() || self.find_handoff.paused {
                return;
            }
            if self.handoff.blocks_input() {
                return;
            }
            if self.terminal.input.takes_ime_newline(text) {
                return;
            }
            // Typing ends an earlier key binding's failure reason (L57).
            self.actions.key_status = None;
            self.refresh_terminal_input();
            let composing = self.terminal.input.composition.marked.is_some();
            if let Some(event) = self.terminal.input.replace(range, text) {
                let latched = !composing && self.key_band_can_apply(window);
                // A Herdr prefix can take the commit as a key.
                if composing || !self.route_typed(&event, latched, window, cx) {
                    if !latched {
                        self.send_terminal(event);
                    } else {
                        let events = crate::shell::key_band::apply_latch(
                            &mut self.shell.frame.key_band,
                            event,
                            self.terminal.input.report_all,
                        );
                        for event in events.into_iter().flatten() {
                            self.send_terminal(event);
                        }
                    }
                }
            } else if !text.is_empty() {
                self.terminal.input.report_drop(&self.observation);
                self.retire_after_dropped_text();
            }
            window.notify_text_input_changed(self.active_focus());
            cx.notify();
            return;
        }
        if !self.smoke_mode && self.setup.busy {
            return;
        }
        self.active_input_mut().replace(range, text, false, None);
        if !self.smoke_mode {
            self.setup.pending = None;
            self.setup.fingerprints.clear();
        }
        eprintln!("yebisu input committed chars={}", text.chars().count());
        self.observation.record(serde_json::json!({"kind":"input", "input":self.active_input().text, "marked":self.active_input().marked}));
        window.notify_text_input_changed(self.active_focus());
        cx.notify();
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_modal {
            return;
        }
        if !self.active_focus().is_focused(window) {
            if self.terminal_owns_text_input() {
                self.terminal.input.reject_mark(text);
                cx.notify();
            }
            return;
        }
        if self.terminal_owns_text_input() {
            if self.find.is_some() || self.find_handoff.paused {
                return;
            }
            if self.handoff.blocks_input() {
                self.terminal.input.reject_mark(text);
                cx.notify();
                return;
            }
            self.actions.key_status = None;
            self.refresh_terminal_input();
            let starting = self.terminal.input.composition.marked.is_none();
            self.terminal.input.mark(text, selected);
            // An empty mark (UIKit clearing one, also as a client retires)
            // drops nothing, so it asks for nothing.
            if !text.is_empty() {
                self.retire_after_dropped_text();
            }
            if starting && self.terminal.input.composition.marked.is_some() {
                self.compose_started_at_bottom(window);
            }
            window.notify_text_input_changed(self.active_focus());
            cx.notify();
            return;
        }
        if !self.smoke_mode && self.setup.busy {
            return;
        }
        self.active_input_mut().replace(range, text, true, selected);
        if !self.smoke_mode {
            self.setup.pending = None;
            self.setup.fingerprints.clear();
        }
        eprintln!("yebisu input marked chars={}", text.chars().count());
        self.observation.record(serde_json::json!({"kind":"input", "input":self.active_input().text, "marked":self.active_input().marked}));
        window.notify_text_input_changed(self.active_focus());
        cx.notify();
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if self.settings_modal {
            return None;
        }
        if !self.terminal_owns_text_input() {
            return self
                .host_field()?
                .bounds_for_range(&self.setup_input, range);
        }
        self.refresh_terminal_input();
        self.terminal.input.destination.as_ref()?;
        let t = &self.terminal;
        let range = if t.input.options.caret_anchor {
            range.start..range.start
        } else {
            range
        };
        Some(t.painter.composition_bounds(
            &t.input.composition.text,
            range,
            t.geometry.cursor(t.live.surface.as_deref()),
            t.geometry.area(t.live.surface.as_deref()),
            &t.font.face(),
            window,
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        if self.settings_modal {
            return None;
        }
        if !self.terminal_owns_text_input() {
            return self.host_field()?.index_for_point(&self.setup_input, point);
        }
        if !self.terminal.geometry.contains(point) {
            return None;
        }
        let t = &self.terminal;
        t.painter.composition_index(
            &t.input.composition.text,
            point,
            t.geometry.cursor(t.live.surface.as_deref()),
            t.geometry.area(t.live.surface.as_deref()),
            &t.font.face(),
            window,
        )
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        if self.settings_modal {
            return None;
        }
        Some(self.active_input().text.encode_utf16().count())
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.settings_modal
            || (self.terminal_owns_text_input()
                && (self.find.is_some() || self.find_handoff.paused))
        {
            return;
        }
        let start = self.active_input().byte(range.start);
        let end = self.active_input().byte(range.end.max(range.start));
        self.active_input_mut().selected = self.active_input().text[..start].encode_utf16().count()
            ..self.active_input().text[..end].encode_utf16().count();
        window.notify_text_selection_changed(self.active_focus());
        cx.notify();
    }
}

#[cfg(test)]
#[path = "input_tests.rs"]
pub(crate) mod tests;

#[cfg(test)]
#[path = "input_hold_tests.rs"]
mod hold_tests;
