use super::field::Field;
use gpui::{prelude::*, *};
use std::sync::atomic::Ordering;
impl Render for Field {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        if self.finder {
            return self.finder_line(cx).into_any_element();
        }
        div()
            .id("palette-field")
            .relative()
            .debug_selector(|| "palette-field".into())
            .track_focus(&self.focus)
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::PALETTE_FIELD,
                "Search commands",
            ))
            .h(px(crate::shell::style::metric::TOUCH))
            .w_full()
            .bg(rgb(0x3b4252))
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus.focus(window, cx)),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| {
                            if this.retired || !this.live.load(Ordering::Acquire) {
                                return;
                            }
                            this.bounds = Some(bounds);
                            #[cfg(any(all(target_os = "ios", target_abi = "sim"), test))]
                            if let Some(qa) = &this.qa {
                                qa.borrow_mut().field = Some(super::qa::rect(bounds));
                            }
                            let text = if this.input.text.is_empty() {
                                "Search commands"
                            } else {
                                &this.input.text
                            };
                            this.painter.paint_composition(
                                text,
                                bounds.origin,
                                bounds,
                                &font("SauceCodePro Nerd Font Mono"),
                                window,
                            );
                            if let Some(cursor) = this.cursor() {
                                let caret = this.painter.composition_bounds(
                                    &this.input.text,
                                    this.input.selected.end..this.input.selected.end,
                                    cursor,
                                    bounds,
                                    &font("SauceCodePro Nerd Font Mono"),
                                    window,
                                );
                                window.paint_quad(fill(caret, rgb(0xd8dee9)));
                            }
                            let _ = cx;
                        });
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .size_full(),
            )
            .into_any_element()
    }
}

impl Field {
    /// The same field in the finder: its own line, no palette colours.
    fn finder_line(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        use crate::shell::{
            finder::{line, view::PLACEHOLDER},
            style::metric,
        };
        let entity = cx.entity();
        div()
            .id("finder-field")
            .debug_selector(|| "finder-field".into())
            .role(Role::TextInput)
            .aria_label(PLACEHOLDER)
            .track_focus(&self.focus)
            .h(px(metric::TOUCH))
            .w_full()
            .flex()
            .items_center()
            .on_key_down(cx.listener(Self::key))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.focus.focus(window, cx)),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| {
                            if this.retired || !this.live.load(Ordering::Acquire) {
                                return;
                            }
                            this.bounds = Some(bounds);
                            line::paint(&this.input, PLACEHOLDER, bounds, window, cx);
                        });
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .w_full()
                .h(px(line::HEIGHT)),
            )
    }
}
