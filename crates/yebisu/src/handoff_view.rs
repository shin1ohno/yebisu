use crate::{
    app::Smoke,
    handoff::{Selection, Stamp},
};
use gpui::{AnyElement, ClipboardItem, Context, Window, div, prelude::*, rgb};

#[path = "handoff_view/hold_selection.rs"]
mod hold_selection;
#[path = "handoff_view/touch_selection.rs"]
pub(crate) mod touch_selection;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
#[path = "handoff_view/touch_selection_qa.rs"]
mod touch_selection_qa;
impl Smoke {
    pub(crate) fn sync_handoff(&mut self) {
        let stamp = if self.terminal_has_keys()
            && self.terminal.navigating.is_none()
            && !self.terminal.reconnect.suspended
        {
            let Ok(live) = self.terminal.link.inbox.try_lock() else {
                return;
            };
            crate::terminal_input::destination(&live, self.terminal.link.generation).map(
                |destination| Stamp {
                    selection: self.board.selection,
                    destination,
                },
            )
        } else {
            None
        };
        self.handoff.sync(stamp);
        let touch_dragging = self.handoff.touch_owner.is_some();
        let Some(selection) = self.handoff.selection.as_mut() else {
            return;
        };
        let frame = self.terminal.live.surface.as_ref().map(|surface| {
            surface
                .popup
                .as_ref()
                .map(|p| &p.frame)
                .unwrap_or(&surface.frame)
        });
        match frame {
            Some(frame) if frame == selection.frame.as_ref() => {}
            // Keep an established (or pointer) selection when output elsewhere
            // leaves its cells unchanged, while dropping an active touch-drag
            // stream on any frame change.
            Some(frame) if !touch_dragging && selection.shown_in(frame) => {
                selection.frame = std::sync::Arc::new(frame.clone());
            }
            _ => {
                self.handoff.selection = None;
                self.handoff.touch_owner = None;
            }
        }
    }
    pub(crate) fn copy_selection(&mut self, cx: &mut Context<Self>) {
        self.copy_selection_with(false, cx);
    }
    pub(crate) fn copy_selection_as_one_line(&mut self, cx: &mut Context<Self>) {
        self.copy_selection_with(true, cx);
    }
    fn copy_selection_with(&mut self, join_wrapped: bool, cx: &mut Context<Self>) {
        self.sync_handoff();
        if let Some(text) = self.handoff.selection.as_ref().and_then(|selection| {
            selection.surface_text(self.terminal.live.surface.as_ref()?, join_wrapped)
        }) {
            #[cfg(test)]
            {
                self.handoff.clipboard_writes += 1;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
            touch_selection_qa::record_copy(cx);
            self.terminal.live.status = "Selection copied".into();
        }
        cx.notify();
    }
    pub(crate) fn toggle_selection(&mut self) {
        self.handoff.passive_highlight = false;
        self.handoff.select_mode ^= true;
        self.handoff.cancel();
        if !self.handoff.select_mode {
            self.handoff.selection = None;
        }
    }
    pub(crate) fn selection_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handoff.touch_owner.take().is_some() {
            self.handoff.selection = None;
        }
        self.sync_handoff();
        if !self.terminal.geometry.contains(event.position) {
            return;
        }
        self.dismiss_ended_rename();
        self.input_port.focus.focus(window, cx);
        self.handoff.passive_highlight = false;
        if self.handoff.stamp.is_some()
            && (self.handoff.select_mode || self.handoff.drag_select || event.click_count >= 2)
        {
            let Some(cell) = self.selection_cell(event.position, None) else {
                return;
            };
            // With Start: Drag (the default) every press starts a selection.
            // A press released on its own cell without Select is a tap, which
            // the status line asks for: selection_up turns it into typing.
            self.handoff.tap_to_type = !self.handoff.select_mode && event.click_count < 2;
            self.handoff.cancel();
            let Some(surface) = &self.terminal.live.surface else {
                return;
            };
            let frame = surface
                .popup
                .as_ref()
                .map(|p| &p.frame)
                .unwrap_or(&surface.frame);
            self.handoff.selection = Some(Selection {
                frame: std::sync::Arc::new(frame.clone()),
                anchor: cell,
                end: cell,
                dragging: true,
            });
        } else {
            self.handoff.selection = None;
            window.request_virtual_keyboard();
        }
        cx.notify();
    }
    fn selection_cell(
        &self,
        point: gpui::Point<gpui::Pixels>,
        anchor: Option<(u16, u16)>,
    ) -> Option<(u16, u16)> {
        let surface = self.terminal.live.surface.as_ref()?;
        self.terminal.geometry.cell_at(surface, point, anchor)
    }
    pub(crate) fn selection_move(&mut self, event: &gpui::MouseMoveEvent, cx: &mut Context<Self>) {
        if self.handoff.touch_owner.is_some()
            || event.pressed_button != Some(gpui::MouseButton::Left)
        {
            return;
        }
        self.selection_move_at(event.position, cx);
    }
    pub(crate) fn selection_move_at(
        &mut self,
        position: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        self.sync_handoff();
        let cell = self
            .handoff
            .selection
            .as_ref()
            .and_then(|selection| self.selection_cell(position, Some(selection.anchor)));
        if let Some(selection) = &mut self.handoff.selection
            && selection.dragging
            && let Some(cell) = cell
        {
            selection.end = cell;
            cx.notify();
        }
    }
    pub(crate) fn selection_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handoff.touch_owner.is_some() {
            return;
        }
        let tap = std::mem::take(&mut self.handoff.tap_to_type);
        let Some(selection) = &mut self.handoff.selection else {
            return;
        };
        if !selection.dragging {
            return;
        }
        selection.dragging = false;
        let single = selection.anchor == selection.end;
        if tap && single && !self.handoff.select_mode {
            // SH1-156: a tap must not leave a selection that blocks typing.
            // Its one cell stays as a passive, copyable highlight (the "Keep
            // highlight" state); input resumes as after a tap with Start:
            // Select, and UIKit is asked for the text responder again.
            self.handoff.passive_highlight = true;
            window.request_virtual_keyboard();
        }
        if self.handoff.copy_on_select {
            self.copy_selection(cx);
        }
        cx.notify();
    }
    pub(crate) fn handoff_controls(&self, cx: &mut Context<Self>) -> AnyElement {
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_4()
            .children(
                [
                    (
                        "select",
                        if self.handoff.select_mode {
                            "Select: On"
                        } else {
                            "Select"
                        },
                    ),
                    (
                        "typing-highlight",
                        if self.handoff.keep_highlight_on_key {
                            "Typing: Keep highlight"
                        } else {
                            "Typing: Clear highlight"
                        },
                    ),
                    ("copy", "Copy"),
                    ("paste", "Paste"),
                    ("paste-image", "Paste image"),
                    (
                        "drag",
                        if self.handoff.drag_select {
                            "Start: Drag"
                        } else {
                            "Start: Select / double tap"
                        },
                    ),
                    (
                        "auto-copy",
                        if self.handoff.copy_on_select {
                            "Copy: On selection"
                        } else {
                            "Copy: Manual"
                        },
                    ),
                ]
                .into_iter()
                .map(|(id, label)| {
                    div()
                        .id(id)
                        .p_2()
                        .bg(rgb(0x3b4252))
                        .child(label)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            match id {
                                "select" => {
                                    this.toggle_selection();
                                    if !this.handoff.select_mode {
                                        // Typing resumes in the terminal, as
                                        // after a tap (SH1-156).
                                        this.take_keyboard(window, cx);
                                    }
                                }
                                "typing-highlight" => {
                                    this.handoff.keep_highlight_on_key ^= true;
                                }
                                "copy" => this.copy_selection(cx),
                                "paste" => this.start_paste(false, cx),
                                "paste-image" => this.start_paste(true, cx),
                                "drag" => this.toggle_selection_setting(false),
                                "auto-copy" => this.toggle_selection_setting(true),
                                _ => {}
                            }
                            cx.notify();
                        }))
                }),
            )
            .into_any_element()
    }
    // The strip and adapter tests share this handler, including immediate draft capture.
    pub(crate) fn toggle_selection_setting(&mut self, copy: bool) {
        if copy {
            self.handoff.copy_on_select ^= true;
        } else {
            self.handoff.drag_select ^= true;
        }
        let values = self.settings_values();
        if let Some(host) = &mut self.settings {
            host.edit(values);
            host.flush();
        }
    }
}

#[cfg(not(all(target_os = "ios", target_abi = "sim")))]
impl Smoke {
    pub(crate) fn handoff_qa_controls(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    pub(crate) fn edit_menu_qa_controls(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    pub(crate) fn native_edit_qa_controls(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
    pub(crate) fn sh1_156_qa_controls(&self, _: &mut Context<Self>) -> Option<AnyElement> {
        None
    }
}

#[cfg(test)]
#[path = "handoff_view/touch_selection_fixture.rs"]
pub(crate) mod touch_selection_fixture;

#[cfg(test)]
#[path = "handoff_view/touch_selection_tests.rs"]
mod touch_selection_tests;

#[cfg(test)]
#[path = "handoff_view/touch_selection_gate_tests.rs"]
mod touch_selection_gate_tests;

#[cfg(test)]
#[path = "handoff_view/touch_selection_stream_tests.rs"]
mod touch_selection_stream_tests;

#[cfg(test)]
#[path = "handoff_view/touch_selection_matrix_tests.rs"]
mod touch_selection_matrix_tests;

#[cfg(test)]
#[path = "handoff_view/touch_selection_scroll_tests.rs"]
mod touch_selection_scroll_tests;

// mutants::with is a host-test seam (hosts/mutants.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "handoff_view/hold_selection_tests.rs"]
mod hold_selection_tests;

#[cfg(all(test, not(target_os = "ios")))]
#[path = "handoff_view/hold_menu_tests.rs"]
mod hold_menu_tests;

#[cfg(all(test, not(target_os = "ios")))]
#[path = "handoff_view/selection_menu_tests.rs"]
mod selection_menu_tests;
