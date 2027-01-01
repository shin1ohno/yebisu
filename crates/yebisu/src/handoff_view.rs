use crate::{
    app::Smoke,
    handoff::{Selection, Stamp},
    terminal_input::GeneratedInput,
};
use gpui::{AnyElement, ClipboardItem, Context, Window, div, prelude::*, rgb};

#[path = "handoff_view/copy_mode.rs"]
pub(crate) mod copy_mode;
#[path = "handoff_view/copy_on_lift.rs"]
mod copy_on_lift;
#[path = "handoff_view/hold_selection.rs"]
mod hold_selection;
#[path = "handoff_view/long_selection.rs"]
pub(crate) mod long_selection;
#[path = "handoff_view/pane_tap.rs"]
mod pane_tap;
#[path = "handoff_view/select_all.rs"]
pub(crate) mod select_all;
#[path = "handoff_view/tap_keyboard.rs"]
pub(crate) mod tap_keyboard;
#[path = "handoff_view/touch_selection.rs"]
pub(crate) mod touch_selection;
#[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
#[path = "handoff_view/touch_selection_qa.rs"]
mod touch_selection_qa;
const NO_LINK: &str = "Paste failed: connection lost";

impl Smoke {
    pub(crate) fn sync_handoff(&mut self) {
        let stamp = if !self.input_modal()
            && self.find.is_none()
            && !self.find_handoff.paused
            && self.terminal.open
            && self.terminal.navigating.is_none()
            && !self.actions.palette.is_open()
            && !self.terminal.reconnect.suspended
            && !self.native_field_open()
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
        self.sync_stamp(stamp);
        if self.sync_copy_mode() || self.sync_long_selection() {
            return;
        }
        let touch_dragging = self.handoff.touch_owner.is_some();
        let Some(selection) = self.handoff.selection.as_mut() else {
            return;
        };
        let shape = self.terminal.shape;
        let shown = self.terminal.live.surface.as_ref().map(|surface| {
            let popup = surface.popup.as_ref();
            (popup.map_or(&surface.frame, |p| &p.frame), surface)
        });
        match shown {
            Some((frame, _)) if frame == selection.frame.as_ref() => {}
            // Keep an established (or pointer) selection when output elsewhere
            // leaves its cells unchanged, while dropping an active touch-drag
            // stream on any frame change.
            Some((frame, surface)) if !touch_dragging && shape.shown_in(selection, surface) => {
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
    /// Whether there was something to copy.
    pub(super) fn copy_selection_with(
        &mut self,
        join_wrapped: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        self.sync_handoff();
        if let Some(asked) = self.copy_unseen(join_wrapped, cx) {
            cx.notify();
            return asked;
        }
        let text = self.selected_text(join_wrapped);
        let copied = text.is_some();
        if let Some(text) = text {
            #[cfg(test)]
            {
                self.handoff.clipboard_writes += 1;
            }
            cx.write_to_clipboard(ClipboardItem::new_string(text));
            #[cfg(any(test, all(target_os = "ios", target_abi = "sim")))]
            touch_selection_qa::record_copy(cx);
            self.terminal.live.status = "Selection copied".into();
        } else if let Some(long) = &self.handoff.long {
            self.terminal.live.status = long.refusal().into();
        }
        cx.notify();
        copied
    }
    pub(crate) fn start_paste(&mut self, image_only: bool, cx: &mut Context<Self>) {
        // What was said about the paste before is not about this one.
        self.paste_notice = None;
        self.input_transition(|this| {
            if !this.paste_behind_resize(image_only, cx) {
                this.start_paste_inner(image_only, cx);
            }
        })
    }
    fn start_paste_inner(&mut self, image_only: bool, cx: &mut Context<Self>) {
        self.refresh_terminal_input();
        self.sync_handoff();
        let Some(stamp) = self.handoff.stamp.clone() else {
            return self.refuse_paste(crate::paste_notice::NO_INPUT, cx);
        };
        // One preparation at a time: cancelled workers keep their slot until exit.
        let ticket = self.handoff.core_ticket.as_ref();
        let upload = self.handoff.cancellation.as_ref();
        let unfinished = self.handoff.workers != 0
            || ticket.is_some_and(|ticket| !ticket.is_finished())
            || upload.is_some_and(|upload| !upload.is_finished());
        if unfinished || self.terminal.input.holds_back() {
            self.terminal.live.status = "Paste refused: preparation busy or frame pending".into();
            let reason = if unfinished {
                "Paste refused: the one before is not finished"
            } else {
                "Paste refused: the terminal is not ready"
            };
            self.refuse_paste(reason, cx);
            self.handoff.refused_tail = self.handoff.preparing;
            cx.notify();
            return;
        }
        self.handoff.copy_mode = None;
        self.handoff.selection = None;
        self.handoff.select_mode = false;
        self.terminal.input.discard();
        // Explicit Paste resumes input (docs/p8-contract.md, settled P8).
        self.terminal.input.fresh_gesture();
        self.flush_terminal();
        self.shell.resume_offer.begun(&stamp.destination);
        if self.terminal.core_mode {
            self.paste_core(stamp.destination, image_only, cx);
            return;
        }
        if self.terminal.link.handle.is_none() {
            return self.refuse_paste(NO_LINK, cx);
        }
        let files = crate::clipboard_file::copied(cx);
        let sends_files = files.is_some();
        // The place in the line of input is held for a minute, and everything
        // after it waits. Files can take longer, so they get theirs when they
        // are on the host.
        let reserved = if sends_files {
            None
        } else {
            match self.reserve_paste(&stamp.destination) {
                Ok(upload) => Some(upload),
                Err(reason) => {
                    self.refuse_paste(&reason, cx);
                    self.terminal.live.status = reason;
                    cx.notify();
                    return;
                }
            }
        };
        self.handoff.preparing = true;
        self.handoff.workers += 1;
        let serial = self.handoff.serial;
        let inbox = self.terminal.link.inbox.clone();
        let destination = stamp.destination.clone();
        #[cfg(test)]
        {
            self.handoff.clipboard_reads += 1;
        }
        #[cfg(test)]
        let publication_gate = self.handoff.publication_gate.take();
        let work = if let Some(files) = files {
            self.terminal.live.status = crate::core_file_paste::STATUS.into();
            let ssh = crate::core_file_paste::Ssh {
                put: self.host_files(),
                host: self.terminal.reconnect.target.clone(),
            };
            let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
            self.handoff.stop = Some(stop.clone());
            cx.background_executor()
                .spawn(async move { ssh.send(files, &stop) })
        } else {
            let payload = crate::terminal_controls::clipboard::read(image_only, cx);
            cx.background_executor().spawn(async move {
                payload.and_then(|payload| {
                    crate::handoff::prepare(
                        payload,
                        sheprd_client::protocol::MAX_CLIPBOARD_IMAGE_PAYLOAD,
                    )
                })
            })
        };
        #[cfg(test)]
        let completion_gate = self.handoff.completion_gate.take();
        cx.spawn(async move |weak, cx| {
            let prepared = work.await;
            #[cfg(test)]
            if let Some(gate) = completion_gate {
                gate.await;
            }
            let failed = |reason: String| crate::Error::Ssh(reason);
            let admitted = weak
                .update(cx, |this, _| {
                    this.sync_handoff();
                    if this.handoff.serial != serial || this.handoff.stamp.as_ref() != Some(&stamp)
                    {
                        return Err(failed("Paste cancelled: target changed".into()));
                    }
                    let prepared = prepared?;
                    let upload = match reserved {
                        Some(upload) => upload,
                        None => this.reserve_paste(&stamp.destination).map_err(failed)?,
                    };
                    Ok((prepared, upload))
                })
                .unwrap_or_else(|_| Err(failed(NO_LINK.into())));
            let result = match admitted {
                // Publication may encode a large wire payload: never run on UI.
                Ok((prepared, upload)) => cx.background_executor()
                    .spawn(async move {
                        // This seam is after UI stamp admission. The live target
                        // check and SDK cancellation gate still run on release.
                        #[cfg(test)]
                        if let Some(gate) = publication_gate { gate.await; }
                        let live = inbox
                            .lock()
                            .map_err(|_| crate::Error::Ssh("Paste state unavailable".into()))?;
                        if crate::terminal_input::destination(&live, destination.generation)
                            .as_ref()
                            != Some(&destination)
                        {
                            return Err(crate::Error::Ssh("Paste target changed".into()));
                        }
                        prepared
                            .publish(upload)
                            .map_err(|e| crate::Error::Ssh(e.to_string()))
                    })
                    .await,
                Err(error) => Err(error),
            };
            let _ = weak.update(cx, |this, cx| {
                this.observation.record(serde_json::json!({"kind":"p8-paste-result","serial":serial,"current":this.handoff.serial==serial,"result":result.as_ref().map(|_|"queued").map_err(|e|e.to_string())}));
                this.handoff.workers = this.handoff.workers.saturating_sub(1);
                // Cancelled workers also release the slot used by native edit availability.
                cx.notify();
                this.sync_handoff();
                if this.handoff.serial != serial {
                    // Files can be on the host by now. One that had gone out before
                    // is no news.
                    if result.is_err() {
                        this.refuse_paste(crate::clipboard_file::CANCELLED, cx);
                    }
                    return;
                }
                this.handoff.preparing = false;
                this.handoff.refused_tail = false;
                match result {
                    Ok(()) => {
                        this.terminal.live.status = "Paste queued".into();
                        let held = std::mem::take(&mut this.handoff.held);
                        for event in held {
                            this.send_terminal(event);
                        }
                    }
                    Err(e) => {
                        let error = crate::core_paste_view::paste_error(e);
                        this.refuse_paste(&error, cx);
                        this.handoff.cancel();
                        this.terminal.live.status = error;
                    }
                }
            });
        })
        .detach();
        cx.notify();
    }
    /// Takes a place for a paste in the line of input to a Herdr 1 host.
    fn reserve_paste(
        &mut self,
        destination: &crate::terminal_input::Destination,
    ) -> Result<sheprd_client::clipboard::ClipboardImageUpload, String> {
        use sheprd_client::protocol::ClientClipboardImageTarget as Target;
        let target = match &destination.target {
            crate::terminal::InputTarget::Pane(id) => Target::Pane(id.clone()),
            crate::terminal::InputTarget::Popup(id) => Target::Popup(id.clone()),
        };
        let handle = self.terminal.link.handle.as_ref().ok_or(NO_LINK)?;
        let upload = handle
            .reserve_clipboard_input(&destination.boot, target)
            .map_err(|error| error.to_string())?;
        self.handoff.cancellation = Some(upload.cancellation_handle());
        Ok(upload)
    }
    pub(crate) fn toggle_selection(&mut self) {
        self.input_transition(|this| this.toggle_selection_inner())
    }
    fn toggle_selection_inner(&mut self) {
        self.handoff.passive_highlight = false;
        self.handoff.select_mode ^= true;
        self.handoff.yield_to_touch();
        self.terminal.input.detach();
        if !self.handoff.select_mode {
            self.handoff.selection = None;
            if !self.find_handoff.paused {
                self.terminal.input.fresh_gesture();
            }
        }
    }
    pub(crate) fn selection_down(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.input_transition(|this| this.selection_down_inner(event, window, cx))
    }
    fn selection_down_inner(
        &mut self,
        event: &gpui::MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.handoff.touch_owner.take().is_some() {
            self.handoff.selection = None;
        }
        self.sync_handoff();
        let tap = !self.handoff.select_mode && event.click_count < 2;
        if !self.terminal.geometry.contains(event.position) {
            if tap {
                self.focus_pane_at(event.position, window, cx);
            }
            return;
        }
        self.terminal_focus.focus(window, cx);
        self.handoff.passive_highlight = false;
        if self.handoff.stamp.is_some()
            && (self.handoff.select_mode || self.handoff.drag_select || event.click_count >= 2)
        {
            let Some(cell) = self.selection_cell(event.position, None) else {
                // A pane's name or padding holds no cell, so no selection
                // starts there and the press is a tap already.
                if tap {
                    self.focus_pane_at(event.position, window, cx);
                }
                return;
            };
            // With Start: Drag (the default) every press starts a selection.
            // A press released on its own cell without Select is a tap, which
            // the status line asks for: selection_up turns it into typing.
            self.handoff.tap_to_type = tap;
            self.handoff.yield_to_touch();
            self.terminal.input.detach();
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
            self.handoff.copy_mode = None;
            self.handoff.selection = None;
            if !self.find_handoff.paused {
                self.terminal.input.fresh_gesture();
            }
            self.press_keyboard(event, window);
            if tap && self.focus_pane_at(event.position, window, cx) {
                // The keyboard stays for the pane that has the keys now.
                self.handoff.keyboard_press = None;
            }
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
        self.keyboard_press_moved(event.position);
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
            if !self.stretch_to(cell)
                && let Some(selection) = &mut self.handoff.selection
            {
                selection.end = cell;
            }
            self.selection_edge(position, cell, cx);
            cx.notify();
        }
    }
    pub(crate) fn selection_up(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.handoff.touch_owner.is_some() {
            return;
        }
        self.keyboard_press_released(window);
        let tap = std::mem::take(&mut self.handoff.tap_to_type);
        let Some(selection) = &mut self.handoff.selection else {
            return;
        };
        if !selection.dragging {
            return;
        }
        selection.dragging = false;
        let single = selection.anchor == selection.end && self.handoff.long.is_none();
        if let Some(long) = &mut self.handoff.long {
            long.rest();
        }
        let cell = selection.anchor;
        if tap && single && !self.handoff.select_mode {
            // SH1-156: a tap must not leave a selection that blocks typing.
            // Its one cell stays as a passive highlight that Copy leaves alone
            // (terminal_view/pointer_selection.rs); input resumes as after a tap with Start:
            // Select, and UIKit is asked for the text responder again.
            self.handoff.passive_highlight = true;
            if !self.find_handoff.paused {
                self.terminal.input.fresh_gesture();
            }
            if self.focus_pane_of(cell, cx) {
                self.request_terminal_keyboard(window, "terminal-tap");
                return;
            }
            self.tap_keyboard(window);
        }
        if self.handoff.copy_on_select {
            self.copy_on_lift(window, cx);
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
                                        this.terminal_focus.focus(window, cx);
                                        window.request_virtual_keyboard();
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

    pub(crate) fn hold_for_paste(&mut self, event: GeneratedInput) -> bool {
        if !self.handoff.hold(event) {
            self.terminal.live.status = "Input refused behind paste".into();
            false
        } else {
            true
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

#[cfg(test)]
#[path = "handoff_view/multi_tap_tests.rs"]
mod multi_tap_tests;

#[cfg(test)]
#[path = "handoff_view/popup_selection_tests.rs"]
mod popup_selection_tests;

#[cfg(test)]
#[path = "handoff_view/keyboard_return_tests.rs"]
mod keyboard_return_tests;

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

// The grace seams are for host tests (grace_seams.rs).
#[cfg(all(test, not(target_os = "ios")))]
#[path = "handoff_view/away_selection_tests.rs"]
mod away_selection_tests;
