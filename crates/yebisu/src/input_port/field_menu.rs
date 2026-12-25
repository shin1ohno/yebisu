//! UIKit's edit menu over a text field, for a person without a hardware
//! keyboard: a long press or a secondary click in the field shows it. What
//! is chosen comes back as the key it stands for (`keys::native_edit`), so
//! the core does it like any other key.
use crate::{app::Smoke, edit_menu::Availability};
use gpui::{
    Context, DispatchPhase, HitboxBehavior, LongPressEvent, Pixels, Point, TouchPhase, Window,
    canvas, prelude::*,
};
use yebisu_input::{FieldId, Place};

/// Takes a long press anywhere in the element it is a child of.
pub(super) fn long_press(id: FieldId, cx: &Context<Smoke>) -> impl IntoElement + use<> {
    let view = cx.entity().downgrade();
    canvas(
        |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |_, hitbox, window, _| {
            window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                if phase == DispatchPhase::Bubble
                    && event.phase == TouchPhase::Started
                    && !window.default_prevented()
                    && hitbox.is_hovered_at(event.start_position, window)
                {
                    let at = event.start_position;
                    view.update(cx, |this, cx| this.show_field_menu(id, at, window, cx))
                        .ok();
                    window.prevent_default();
                    cx.stop_propagation();
                }
            });
        },
    )
    .absolute()
    .inset_0()
}

impl Smoke {
    /// The menu at `at` in the field, which gets the cursor there; a press on
    /// the selected text keeps the selection, to copy it. The input source
    /// keeps its own cursor inside a composition, and there is no menu then.
    pub(super) fn show_field_menu(
        &mut self,
        id: FieldId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let had_cursor = self.field_has_cursor(id);
        self.focus_field(id, window, cx);
        let port = &mut self.input_port;
        if port.core.composing() {
            return;
        }
        let caret = port.core.field(id).and_then(|document| {
            let offset = port.painted.get(&id)?.index_for_point(document, at)?;
            let selected = document.selected();
            let kept = had_cursor && !selected.is_empty() && selected.contains(&offset);
            (!kept).then_some(offset)
        });
        if let Some(caret) = caret {
            let effects = port.core.select_in(id, caret..caret);
            self.carry_out(effects, Some(window), cx);
        }
        self.dismiss_edit_menu(window);
        self.hide_field_menu(window);
        let handle = window.window_handle();
        let edits = self.field_edits();
        self.edit_menu.presenter.publish(handle, edits);
        self.edit_menu.field = self.edit_menu.presenter.present(handle, at);
        cx.notify();
    }

    fn hide_field_menu(&mut self, window: &Window) {
        if let Some(token) = self.edit_menu.field.take() {
            let handle = window.window_handle();
            self.edit_menu.presenter.dismiss(handle, token);
        }
    }

    /// Once per frame: the menu goes with its field, and with UIKit's word
    /// that it is gone.
    pub(crate) fn check_field_menu(&mut self, window: &Window) {
        let gone = self.edit_menu.field.is_some_and(|token| {
            let handle = window.window_handle();
            self.field_edits().is_none()
                || self.edit_menu.presenter.revoked(handle, token).is_some()
        });
        if gone {
            self.hide_field_menu(window);
        }
    }

    /// What the menu can do in the field with the cursor.
    pub(crate) fn field_edits(&self) -> Option<Availability> {
        let core = &self.input_port.core;
        let Place::Field(id) = core.place() else {
            return None;
        };
        let document = core.field(*id)?;
        let selected = document.selected_text().is_some();
        let enabled = self.field_takes_text(*id);
        Some(Availability {
            copy: selected,
            cut: selected && enabled,
            paste: enabled,
            select_all: !document.is_empty(),
        })
    }
}

#[cfg(test)]
#[path = "field_menu_tests.rs"]
mod tests;
