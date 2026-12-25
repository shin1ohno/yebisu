//! The one text field. It draws `Core::field(id)` with the caret, the
//! selection and the marked text, takes a tap that places the caret, and
//! records where it drew. It has no state, no focus handle, no key listener
//! and no text input handler: typing is the root's.
//!
//! A new field needs a `FieldId` in `world::field`, its place in the layer
//! of its surface (`Smoke::input_layer`), the text it opens with
//! (`field_opens_with`) and what its keys do (`Smoke::field_event`).
pub(crate) use super::field_paint::Look;
use super::{field_menu, field_paint::FieldPaint};
use crate::app::Smoke;
use gpui::{
    Context, Div, MouseButton, MouseDownEvent, MouseMoveEvent, SharedString, Stateful, Window,
    canvas, div, prelude::*,
};
use yebisu_input::FieldId;

pub(crate) struct InputField {
    id: FieldId,
    /// The element id and debug selector.
    name: &'static str,
    look: Look,
    /// In place of the look's, for a text that is known only now.
    placeholder: SharedString,
}

impl InputField {
    pub(crate) const fn new(id: FieldId, name: &'static str, look: Look) -> Self {
        Self {
            id,
            name,
            look,
            placeholder: SharedString::new_static(look.placeholder),
        }
    }

    pub(crate) fn placeholder(mut self, text: impl Into<SharedString>) -> Self {
        self.placeholder = text.into();
        self
    }

    /// The field as an element to style and place; it fills its own box.
    pub(crate) fn render(self, cx: &mut Context<Smoke>) -> Stateful<Div> {
        let Self {
            id,
            name,
            look,
            placeholder,
        } = self;
        let view = cx.entity();
        div()
            .id(SharedString::from(name))
            .debug_selector(move || name.into())
            .relative()
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.tap_field(id, event, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                    this.show_field_menu(id, event.position, window, cx);
                }),
            )
            .child(field_menu::long_press(id, cx))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                if event.pressed_button == Some(MouseButton::Left) {
                    this.drag_field(id, event, cx);
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        view.update(cx, |this, cx| {
                            // A field a job reads keeps the cursor's place
                            // and shows no caret: it takes no text.
                            let cursor = this.field_takes_text(id);
                            let core = &this.input_port.core;
                            let document = core.field(id).cloned();
                            let accent = core.accent().filter(|_| cursor).map(str::to_owned);
                            let painted = FieldPaint::paint(
                                &document.unwrap_or_default(),
                                accent.as_deref().unwrap_or_default(),
                                look,
                                &placeholder,
                                cursor,
                                bounds,
                                window,
                                cx,
                            );
                            this.input_port.painted.insert(id, painted);
                        });
                    },
                )
                .size_full(),
            )
    }
}

impl Smoke {
    /// A tap gives the field the cursor and puts the caret where it is; two
    /// select the word, three everything.
    fn tap_field(
        &mut self,
        id: FieldId,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.focus_field(id, window, cx);
        let port = &mut self.input_port;
        let at = port.core.field(id).and_then(|document| {
            let at = port.painted.get(&id)?;
            let at = at.index_for_point(document, event.position)?;
            port.drag_from = at;
            Some(match event.click_count {
                0 | 1 => at..at,
                2 => document.word_at(at),
                _ => 0..document.len(),
            })
        });
        // The input source keeps its own cursor inside a composition.
        if let Some(range) = at
            && !port.core.composing()
        {
            let effects = port.core.select_in(id, range);
            self.carry_out(effects, Some(window), cx);
        }
        cx.notify();
    }

    /// Gives a field of an open surface the cursor and the keyboard.
    pub(crate) fn focus_field(&mut self, id: FieldId, window: &mut Window, cx: &mut Context<Self>) {
        self.take_keyboard(window, cx);
        self.sync_input(Some(window), cx);
        let effects = self.with_core(|core, keys| core.focus(id, keys));
        self.carry_out(effects, Some(window), cx);
        cx.notify();
    }

    fn drag_field(&mut self, id: FieldId, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if !self.field_has_cursor(id) || self.input_port.core.composing() {
            return;
        }
        let port = &mut self.input_port;
        let range = port.core.field(id).and_then(|document| {
            let at = port.painted.get(&id)?;
            let at = at.index_for_point(document, event.position)?;
            Some(port.drag_from.min(at)..port.drag_from.max(at))
        });
        if let Some(range) = range {
            let effects = port.core.select_in(id, range);
            self.carry_out(effects, None, cx);
            cx.notify();
        }
    }
}

#[cfg(test)]
impl Smoke {
    /// The text the last frame drew in a field, its placeholder included.
    pub(crate) fn drawn_in_field(&self, id: FieldId) -> Option<&str> {
        self.input_port.painted.get(&id).map(FieldPaint::drawn)
    }
}
