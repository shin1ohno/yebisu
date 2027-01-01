//! UIKit's text system, through GPUI's text input handler. Every method asks
//! the core at the moment it is called; the handler has no state.
use super::{effects::Effects, keymap::Keys, wire};
use crate::{app::Smoke, input_target::Target};
use gpui::{
    App, Bounds, ClipboardItem, Context, ElementInputHandler, Entity, EntityInputHandler,
    InputHandler, Pixels, Point, TextInputConfiguration, UTF16Selection, Window,
};
use std::ops::Range;
use yebisu_input::{Effect, FieldEvent, Place, Recorder};

impl Smoke {
    /// UIKit is about to be given a printable press first, as its input
    /// source composes (herdr-uikit `key_routing.rs`). Asked once per press.
    pub(crate) fn input_ime_press(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.before_press(true, window, cx);
        let option = window.modifiers().alt;
        let (first, effects) = self.with_core(|core, keys| core.ime_press(option, keys));
        self.carry_out(effects, Some(window), cx);
        first
    }

    /// Text comes from UIKit, and `give` tells the core. A failure told
    /// before is over then, unless the text is no news: UIKit repeats the end
    /// of a composition whose terminal is gone, which the failure is about.
    fn text_comes(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        give: impl FnOnce(&mut Recorder<Target>, &mut Keys<'_>) -> Effects,
    ) {
        self.input_port.events += 1;
        let told = self.actions.key_status.take();
        self.before_input(window, cx);
        let composing = self.composing_at_terminal();
        let held = self.input_port.core.held_text().len();
        let effects = self.with_core(give);
        let news = effects.iter().any(|effect| *effect != Effect::AskQuiet)
            || self.input_port.core.held_text().len() > held;
        self.carry_out(effects, Some(window), cx);
        if !news && self.actions.key_status.is_none() {
            self.actions.key_status = told;
        }
        self.composition_began(composing, window);
        cx.notify();
    }

    /// `before`: whether something was composed at the terminal already.
    fn composition_began(&mut self, before: bool, window: &mut Window) {
        if !before && self.composing_at_terminal() {
            self.compose_started_at_bottom(window);
        }
    }

    /// The marked text of a field changed, which the core has no event for.
    fn marked_in_field(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Place::Field(id) = *self.input_port.core.place() {
            self.field_event(id, FieldEvent::Changed, window, cx);
        }
    }

    /// Copy, Cut and Select All of UIKit over a composition. Its keys are
    /// UIKit's, so the core passes the press on; UIKit answers with this and
    /// has no text of its own to do it to. What is left of the composition
    /// goes on. Paste is the core's: it ends the composition and goes in
    /// behind it.
    #[cfg(any(target_os = "ios", test))]
    pub(crate) fn edit_composition(
        &mut self,
        action: crate::edit_menu::EditAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::edit_menu::EditAction;
        let core = &mut self.input_port.core;
        let Place::Field(id) = *core.place() else {
            return false;
        };
        if action == EditAction::Paste || !core.composing() {
            return false;
        }
        let Some(document) = core.field(id) else {
            return false;
        };
        let (selected, all) = (document.selected(), 0..document.len());
        let text = document.selected_text().map(str::to_owned);
        match (action, text) {
            (EditAction::SelectAll, _) => {
                let effects = core.select_in(id, all);
                self.carry_out(effects, Some(window), cx);
            }
            (_, None) => {}
            (_, Some(text)) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                if action == EditAction::Cut {
                    self.replace_text_in_range(Some(selected), "", window, cx);
                }
            }
        }
        cx.notify();
        true
    }

    /// Where typing goes is drawn here.
    pub(super) fn input_bounds(&self) -> Bounds<Pixels> {
        let field = match self.input_port.core.place() {
            Place::Field(id) => self.input_port.painted.get(id).and_then(|f| f.bounds()),
            Place::Terminal(_) | Place::Nowhere => None,
        };
        field.or(self.terminal.canvas_bounds).unwrap_or_default()
    }
}

impl EntityInputHandler for Smoke {
    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        self.takes_text()
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        *actual = None;
        let document = self.input_port.core.document()?;
        let range = document.clamp(range);
        let text = document.slice(&range)?.to_owned();
        *actual = Some(range);
        Some(text)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        self.asked_by_uikit(window);
        let document = self.input_port.core.document()?;
        Some(UTF16Selection {
            range: document.selected(),
            reversed: document.reversed(),
        })
    }

    /// With marked text a press goes to UIKit without a word. The core has to
    /// hear of every key: it passes on what is for the composition, and keeps
    /// what UIKit would lose or what is for another place.
    fn marked_text_range(
        &self,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Range<usize>> {
        if self.routes_press(window) {
            return None;
        }
        self.input_port.core.document()?.marked()
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.input_port.core.document()?.len())
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.before_input(window, cx);
        let effects = self.with_core(|core, keys| core.unmark(keys));
        self.carry_out(effects, Some(window), cx);
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(stroke) = wire::control_letter(text) {
            // The key it stands for, which a prefix or a latch may wait for.
            return self.tap_key(&stroke, window, cx);
        }
        if self.herdr_prefix_context() {
            self.poll_host_keys(cx);
        }
        self.text_comes(window, cx, |core, keys| core.insert(range, text, keys));
        if self.input_port.core.composing() {
            // An edit inside the marked text.
            self.marked_in_field(window, cx);
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.text_comes(window, cx, |core, keys| {
            core.mark(range, text, selected, keys)
        });
        self.marked_in_field(window, cx);
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.before_input(window, cx);
        self.input_port.core.select(range);
        cx.notify();
    }

    /// Where the text is drawn, in the coordinates it is drawn with.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let document = self.input_port.core.document()?;
        if let Place::Field(id) = self.input_port.core.place() {
            let painted = self.input_port.painted.get(id)?;
            let shown = self.input_port.core.field(*id);
            if shown.is_some_and(|shown| std::ptr::eq(shown, document)) {
                return painted.bounds_for_range(document, range);
            }
            // UIKit still has the document of the place that was left: its
            // candidates go where the cursor is drawn now.
            return Some(painted.caret());
        }
        let view = &self.terminal;
        // UIKit counts from the start of its document; what the program has
        // of it is not drawn here.
        let (text, offset) = self.input_port.core.waiting();
        let start = range.start.saturating_sub(offset);
        let end = if view.input.options.caret_anchor {
            start
        } else {
            range.end.saturating_sub(offset)
        };
        Some(view.painter.composition_bounds(
            text,
            start..end,
            view.geometry.cursor(view.live.surface.as_deref()),
            view.geometry.area(view.live.surface.as_deref()),
            &gpui::font(view.font.family.clone()),
            window,
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let document = self.input_port.core.document()?;
        if let Place::Field(id) = self.input_port.core.place() {
            let painted = self.input_port.painted.get(id)?;
            return painted.index_for_point(document, point);
        }
        let view = &self.terminal;
        if !view.geometry.contains(point) {
            return None;
        }
        let (text, offset) = self.input_port.core.waiting();
        let index = view.painter.composition_index(
            text,
            point,
            view.geometry.cursor(view.live.surface.as_deref()),
            view.geometry.area(view.live.surface.as_deref()),
            &gpui::font(view.font.family.clone()),
            window,
        );
        index.map(|index| index + offset)
    }
}

/// The window's one text input handler: GPUI's element handler, except for
/// which presses the input source gets first.
pub(super) struct RootInputHandler {
    element: ElementInputHandler<Smoke>,
    view: Entity<Smoke>,
}

impl RootInputHandler {
    pub(super) fn new(bounds: Bounds<Pixels>, view: Entity<Smoke>) -> Self {
        Self {
            element: ElementInputHandler::new(bounds, view.clone()),
            view,
        }
    }
}

impl InputHandler for RootInputHandler {
    fn selected_text_range(
        &mut self,
        ignore_disabled_input: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<UTF16Selection> {
        self.element
            .selected_text_range(ignore_disabled_input, window, cx)
    }

    fn marked_text_range(&mut self, window: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        self.element.marked_text_range(window, cx)
    }

    fn text_for_range(
        &mut self,
        range_utf16: Range<usize>,
        adjusted_range: &mut Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<String> {
        self.element
            .text_for_range(range_utf16, adjusted_range, window, cx)
    }

    fn replace_text_in_range(
        &mut self,
        replacement_range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element
            .replace_text_in_range(replacement_range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range_utf16: Option<Range<usize>>,
        new_text: &str,
        new_selected_range: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element.replace_and_mark_text_in_range(
            range_utf16,
            new_text,
            new_selected_range,
            window,
            cx,
        );
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut App) {
        self.element.unmark_text(window, cx);
    }

    fn paste(&mut self, item: ClipboardItem, window: &mut Window, cx: &mut App) {
        self.element.paste(item, window, cx);
    }

    fn bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Bounds<Pixels>> {
        self.element.bounds_for_range(range_utf16, window, cx)
    }

    fn selection_bounds_for_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) -> Vec<Bounds<Pixels>> {
        self.element
            .selection_bounds_for_range(range_utf16, window, cx)
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<usize> {
        self.element.character_index_for_point(point, window, cx)
    }

    fn set_selected_text_range(
        &mut self,
        range_utf16: Range<usize>,
        window: &mut Window,
        cx: &mut App,
    ) {
        self.element
            .set_selected_text_range(range_utf16, window, cx);
    }

    fn element_bounds(&mut self, window: &mut Window, cx: &mut App) -> Option<Bounds<Pixels>> {
        self.element.element_bounds(window, cx)
    }

    fn text_length_utf16(&mut self, window: &mut Window, cx: &mut App) -> Option<usize> {
        self.element.text_length_utf16(window, cx)
    }

    fn apple_press_and_hold_enabled(&mut self) -> bool {
        self.element.apple_press_and_hold_enabled()
    }

    fn accepts_text_input(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.element.accepts_text_input(window, cx)
    }

    fn text_input_editable_range(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Range<usize>> {
        self.element.text_input_editable_range(window, cx)
    }

    fn prefers_ime_for_printable_keys(&mut self, window: &mut Window, cx: &mut App) -> bool {
        self.view
            .update(cx, |view, cx| view.input_ime_press(window, cx))
    }

    fn text_input_configuration(
        &mut self,
        window: &mut Window,
        cx: &mut App,
    ) -> TextInputConfiguration {
        self.element.text_input_configuration(window, cx)
    }
}
