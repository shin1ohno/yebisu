use super::field::Field;
use gpui::{prelude::*, *};
use std::ops::Range;
use std::sync::atomic::Ordering;
// Each callback first offers itself to the terminal input path (`forward`);
// a refused or unretired callback keeps this field's own reply unchanged.
impl EntityInputHandler for Field {
    fn accepts_text_input(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if let Some(accepted) =
            self.forward(window, cx, |s, window, cx| s.accepts_text_input(window, cx))
        {
            return accepted;
        }
        // GPUI must advertise the focused successor so UIKit can acquire its
        // replacement. Editing callbacks remain fenced until acknowledgement.
        !self.retired && self.live.load(Ordering::Acquire) && self.focus.is_focused(window)
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if let Some(text) = self.forward(window, cx, |s, window, cx| {
            s.text_for_range(range.clone(), actual, window, cx)
        }) {
            return text;
        }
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
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if let Some(selection) = self.forward(window, cx, |s, window, cx| {
            s.selected_text_range(ignore_disabled_input, window, cx)
        }) {
            return selection;
        }
        Some(UTF16Selection {
            range: self.input.selected.clone(),
            reversed: false,
        })
    }
    fn marked_text_range(
        &self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        if let Some(marked) =
            self.forward(window, cx, |s, window, cx| s.marked_text_range(window, cx))
        {
            return marked;
        }
        self.input.marked.clone()
    }
    fn text_length_utf16(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        if let Some(length) =
            self.forward(window, cx, |s, window, cx| s.text_length_utf16(window, cx))
        {
            return length;
        }
        Some(self.input.text.encode_utf16().count())
    }
    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self
            .forward(window, cx, |s, window, cx| s.unmark_text(window, cx))
            .is_some()
        {
            return;
        }
        if !self.retired
            && self.live.load(Ordering::Acquire)
            && self.native_ready.load(Ordering::Acquire)
        {
            self.input.marked = None;
            self.changed(window, cx);
        }
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::measure::key();
        if self
            .forward(window, cx, |s, window, cx| {
                s.replace_text_in_range(range.clone(), text, window, cx)
            })
            .is_some()
        {
            return;
        }
        self.replace(range, text, false, None, window, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::measure::key();
        if self
            .forward(window, cx, |s, window, cx| {
                s.replace_and_mark_text_in_range(range.clone(), text, selected.clone(), window, cx)
            })
            .is_some()
        {
            return;
        }
        self.replace(range, text, true, selected, window, cx);
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        element: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if let Some(bounds) = self.forward(window, cx, |s, window, cx| {
            s.bounds_for_range(range.clone(), element, window, cx)
        }) {
            return bounds;
        }
        if self.finder {
            let field = self.bounds?;
            return Some(crate::shell::finder::line::bounds_for(
                &self.input,
                range,
                field,
                window,
            ));
        }
        Some(self.painter.composition_bounds(
            &self.input.text,
            range,
            self.cursor()?,
            self.bounds?,
            &font("SauceCodePro Nerd Font Mono"),
            window,
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if let Some(index) = self.forward(window, cx, |s, window, cx| {
            s.character_index_for_point(point, window, cx)
        }) {
            return index;
        }
        if self.finder {
            let field = self.bounds?;
            return Some(crate::shell::finder::line::index_at(
                &self.input,
                point,
                field,
                window,
            ));
        }
        self.painter.composition_index(
            &self.input.text,
            point,
            self.cursor()?,
            self.bounds?,
            &font("SauceCodePro Nerd Font Mono"),
            window,
        )
    }
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self
            .forward(window, cx, |s, window, cx| {
                s.set_selected_text_range(range.clone(), window, cx)
            })
            .is_some()
        {
            return;
        }
        if self.retired
            || !self.live.load(Ordering::Acquire)
            || !self.native_ready.load(Ordering::Acquire)
        {
            return;
        }
        let start = self.input.byte(range.start);
        let end = self.input.byte(range.end.max(range.start));
        self.input.selected = self.input.text[..start].encode_utf16().count()
            ..self.input.text[..end].encode_utf16().count();
        self.changed(window, cx);
    }
}
