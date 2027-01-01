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
        // Under a page of the device session nothing is typed, so no keyboard
        // comes up for it.
        #[cfg(any(test, feature = "device-check"))]
        if self.device_check.covers() {
            return false;
        }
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
        check_tap!(@gate(crate::device_check::recorder::whose(self), gate));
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
                check_tap!(@because("unmarked"));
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
        check_tap!(@typing(crate::device_check::recorder::whose(self), text, self.active_input()));
        self.commit_text(range, text, window, cx);
        check_tap!(@typed(self.active_input()));
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        check_tap!(@marking(
            crate::device_check::recorder::whose(self),
            text,
            selected.as_ref(),
            self.active_input()
        ));
        self.mark_text(range, text, selected, window, cx);
        check_tap!(@marked(self.active_input()));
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
            let field = self.host_field()?;
            let offered = field.bounds_for_range(&self.setup_input, range.clone());
            check_tap!(@asked_line(
                crate::device_check::recorder::whose(self),
                &self.setup_input,
                &range,
                offered,
                field.drawn_line()
            ));
            return offered;
        }
        self.refresh_terminal_input();
        self.terminal.input.destination.as_ref()?;
        let t = &self.terminal;
        let area = t.geometry.area(t.live.surface.as_deref());
        let offered = t.painter.composition_bounds(
            &t.input.composition.text,
            if t.input.options.caret_anchor {
                range.start..range.start
            } else {
                range.clone()
            },
            t.geometry.cursor(t.live.surface.as_deref()),
            area,
            &gpui::font(t.font.family.clone()),
            window,
        );
        check_tap!(@asked(
            crate::device_check::recorder::whose(self),
            &t.input.composition,
            &range,
            offered,
            area,
            t.painter.drawn().as_ref(),
            t.input.options.caret_anchor
        ));
        Some(offered)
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
            &gpui::font(t.font.family.clone()),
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

#[cfg(any(target_os = "ios", test))]
impl Smoke {
    /// `replace_text_in_range` without the session's taps around it.
    fn commit_text(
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
            // Typing ends an earlier key binding's failure reason (L57).
            self.actions.key_status = None;
            self.refresh_terminal_input();
            if self.typed_on_elsewhere(text, window) {
                return;
            }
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
    /// `replace_and_mark_text_in_range` without the session's taps around it.
    fn mark_text(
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
}

#[cfg(test)]
#[path = "input_tests.rs"]
mod tests;

#[cfg(test)]
#[path = "input_hold_tests.rs"]
mod hold_tests;
