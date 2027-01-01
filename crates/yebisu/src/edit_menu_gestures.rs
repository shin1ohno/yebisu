use crate::{
    app::Smoke,
    edit_menu::MenuToken,
    hosts::mutants::{Mutant, mutated},
};
use gpui::{
    Context, DispatchPhase, HitboxBehavior, LongPressEvent, Modifiers, MouseButton, MouseDownEvent,
    Pixels, Point, TouchDragEvent, TouchPhase, Window, canvas, prelude::*,
};

/// A pointer press that asks for the edit menu: the secondary button, or the
/// primary button with Control alone (iPadOS's Control-click).
pub(crate) fn secondary_press(button: MouseButton, modifiers: &Modifiers) -> bool {
    match button {
        MouseButton::Right => true,
        MouseButton::Left => modifiers.control && modifiers.number_of_modifiers() == 1,
        _ => false,
    }
}

impl Smoke {
    /// The edit menu a long press or a secondary click at `at` asks for.
    /// While typing is paused for a selection, the edit bar (Copy, Copy as
    /// One Line, Paste, Paste image, Cancel) already is the selection's
    /// menu: it moves next to the selection, where iPadOS puts its edit
    /// menu (`shell/edit_bar_place.rs`), and no iPadOS menu shows beside it
    /// (SH1-758). Otherwise the iPadOS menu shows at `at`. Returns the
    /// iPadOS menu's token, `None` when none shows.
    fn edit_menu_at(
        &mut self,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<MenuToken> {
        if !self.is_selecting() || mutated(Mutant::SelectionNativeMenu) {
            return self.present_edit_menu(at, window, cx);
        }
        // As the iPadOS menu does, the press focuses the terminal.
        self.terminal_focus.focus(window, cx);
        self.dismiss_edit_menu(window);
        self.place_edit_bar_at_selection();
        crate::qa_ax::count("menu_bar");
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        self.sh1_152_bar();
        cx.notify();
        None
    }

    /// A secondary click on the terminal's content area opens the edit menu
    /// there; anywhere else (sidebar, rail, tab row, status bar, an overlay)
    /// it opens nothing. The SDK leaves UIKit's own secondary-click menu
    /// empty (herdr-uikit af7c496), so this is the only edit menu a pointer
    /// can open. With a selection it is the edit bar (`edit_menu_at`).
    pub(crate) fn secondary_click(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        crate::qa_ax::count("menu_secondary");
        if self.find.is_none()
            && !window.default_prevented()
            && self.terminal.geometry.contains(event.position)
            && !self.front_layers.covers(event.position, window)
        {
            if self.edit_menu_at(event.position, window, cx).is_some() {
                crate::qa_ax::count("menu_presented");
            }
            window.prevent_default();
            cx.stop_propagation();
        }
    }

    pub(crate) fn edit_menu_canvas(&self, cx: &Context<Self>) -> impl IntoElement + use<> {
        let paint = self.terminal_paint_callback(cx);
        let entity = cx.entity().downgrade();
        #[cfg(any(test, feature = "device-check"))]
        let front_layers = self.front_layers.clone();
        canvas(
            |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
            move |bounds, hitbox, window, cx| {
                check_tap!(@ground(&hitbox, &front_layers));
                let press_entity = entity.clone();
                let press_hitbox = hitbox.clone();
                // Every press in the window, before the layer that takes it
                // can close: whose the taps that follow it are.
                window.on_mouse_event(move |event: &MouseDownEvent, phase, window, cx| {
                    if phase == DispatchPhase::Capture && event.click_count < 2 {
                        let over = press_hitbox.is_hovered_at(event.position, window);
                        let _ = press_entity.update(cx, |this, _| {
                            this.handoff.foreign_press =
                                !over || this.front_layers.covers(event.position, window);
                        });
                    }
                });
                let touch_entity = entity.clone();
                let touch_hitbox = hitbox.clone();
                window.on_mouse_event(move |event: &TouchDragEvent, phase, window, cx| {
                    let hovered = touch_hitbox.is_hovered_at(event.start_position, window);
                    let _ = touch_entity.update(cx, |this, cx| {
                        if phase == DispatchPhase::Bubble
                            && event.phase == TouchPhase::Started
                            && hovered
                        {
                            crate::qa_ax::count("touch_selection_probe");
                        }
                        this.touch_selection(event, phase, hovered, window, cx);
                    });
                });
                window.on_mouse_event(move |event: &LongPressEvent, phase, window, cx| {
                    if phase != DispatchPhase::Bubble {
                        return;
                    }
                    let _ = entity.update(cx, |this, cx| {
                        match event.phase {
                            // A new press never continues an earlier hold.
                            TouchPhase::Started => this.handoff.hold = None,
                            TouchPhase::Cancelled => this.hold_selection_cancelled(cx),
                            _ => {}
                        }
                        match event.phase {
                            TouchPhase::Started
                                if !window.default_prevented()
                                    && hitbox.is_hovered_at(event.start_position, window)
                                    && this.terminal.geometry.contains(event.start_position)
                                    && !this.front_layers.covers(event.start_position, window) =>
                            {
                                // A link outside an active selection: the link
                                // card instead of the edit menu (option B).
                                if !this.url_card_long_press(event.start_position, window, cx) {
                                    this.edit_menu.gesture =
                                        this.edit_menu_at(event.start_position, window, cx);
                                    // Touch and hold, then drag selects
                                    // (handoff_view/hold_selection.rs).
                                    this.arm_hold_selection(event.start_position);
                                }
                                window.prevent_default();
                                cx.stop_propagation();
                            }
                            TouchPhase::Moved => this.hold_selection_moved(
                                event.start_position,
                                event.position,
                                window,
                                cx,
                            ),
                            TouchPhase::Ended => {
                                this.url_card_release(window, cx);
                                this.hold_selection_ended(event.position, window, cx);
                            }
                            TouchPhase::Cancelled if this.url_card_cancelled(cx) => {}
                            TouchPhase::Cancelled => {
                                if let Some(token) = this.edit_menu.gesture.take()
                                    && this
                                        .edit_menu
                                        .ticket
                                        .as_ref()
                                        .is_some_and(|ticket| ticket.token == token)
                                {
                                    this.dismiss_edit_menu(window);
                                }
                            }
                            _ => {}
                        }
                    });
                });
                paint(bounds, (), window, cx);
            },
        )
        .size_full()
    }
}
