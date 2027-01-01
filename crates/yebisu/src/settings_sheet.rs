mod erase;
mod view;
pub(crate) use view::{
    FeedbackState, button, family::Picker as FamilyPicker, key_rows::KeyRowsView,
};
// Modal adapter shared by production sheet and nested confirmation.
use crate::app::Smoke;
use gpui::{Context, Window};

#[cfg(test)]
thread_local! {
    /// How often `installed_families` ran on this thread.
    static FAMILY_LISTS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The families the Fonts page offers. It reads every installed font, so it
/// never runs at launch or on the UI thread (issue 1304).
fn installed_families(text_system: &gpui::TextSystem, shown: bool) -> Vec<String> {
    #[cfg(test)]
    FAMILY_LISTS.with(|lists| lists.set(lists.get() + 1));
    view::family::offered(text_system, text_system.all_font_names(), shown)
}

impl Smoke {
    pub(crate) fn install_settings_shortcut(&mut self, window: &Window, cx: &mut Context<Self>) {
        if self.settings_shortcut.is_some() {
            return;
        }
        // The terminal may have no focus while disconnected or covered by an overlay.
        let owner = window.window_handle();
        let view = cx.entity().downgrade();
        self.settings_shortcut = Some(cx.intercept_keystrokes(move |event, window, app| {
            if window.window_handle() != owner {
                return;
            }
            let shortcut = crate::terminal_controls::is_settings_shortcut(&event.keystroke);
            let _ = view.update(app, |this, cx| {
                if !shortcut {
                    // The Host field is no element of its own to hear keys.
                    if this.host_field_line_edit(&event.keystroke, window, cx) {
                        cx.stop_propagation();
                        window.prevent_default();
                    }
                    return;
                }
                // If the terminal owns the key path, its handler opens Settings once.
                let terminal_receives_key = this.terminal.open
                    && this.shell.fit.too_small.is_none()
                    && this.terminal_focus.is_focused(window);
                if this.actions.herdr_prefix && !terminal_receives_key {
                    if !this.settings_modal {
                        this.open_settings_from_shortcut(window, cx);
                    }
                    cx.stop_propagation();
                    window.prevent_default();
                }
            });
        }));
    }

    pub(crate) fn begin_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.settings_modal {
            return;
        }
        self.put_compose_away(cx);
        self.settings_modal = true;
        self.actions.host_keys.clear_press();
        self.actions.key_status = None;
        if let Some(core) = &self.terminal.core {
            core.invalidate_input();
        }
        self.settings_focus.focus(window, cx);
        if let Some(host) = &mut self.settings {
            host.keys.view_open();
            host.erase.leave();
        }
        self.key_ticket = None;
        self.read_key_on_page_open(cx);
        if self.settings_page == crate::settings_pages::Page::Appearance {
            self.open_host_entry(cx);
        }
        if self.settings_fonts.is_empty() && !self.settings_fonts_loading {
            self.settings_fonts_loading = true;
            let shown = self.settings_family.shown;
            let text_system = cx.text_system().clone();
            let work = cx
                .background_executor()
                .spawn(async move { installed_families(&text_system, shown) });
            cx.spawn(async move |weak, cx| {
                let fonts = work.await;
                let _ = weak.update(cx, |this, cx| {
                    this.complete_settings_font_enumeration(fonts, cx);
                });
            })
            .detach();
        }
        self.actions.palette.retire();
        self.actions.consumed.clear();
        self.terminal.input.detach();
        // The sheet takes text input away from the terminal; a late UIKit
        // commit after it closes stays fenced until a fresh key press
        // (settings_sheet/tests.rs, sh1_156_tap_tests.rs). A detach alone no
        // longer invents a discard (SH1-156 D1).
        self.terminal.input.fence();
        self.cover_selection();
        self.handoff.cancel();
        self.handoff.select_mode = false;
        self.terminal.needs_focus = false;
        window.notify_text_input_changed(&self.terminal_focus);
        cx.notify();
    }

    /// The page with the iPad's SSH public key reads it when it opens, as
    /// Add host does (shell/hosts_sheet/actions.rs): on the device-key
    /// worker, never this thread, with the page's usual failure line. The
    /// page's Read button stays as the retry. A read still running for an
    /// earlier opening cannot show its key here (key_ops.rs drops it), so
    /// this opening reads as soon as that one ends.
    pub(crate) fn read_key_on_page_open(&mut self, cx: &mut Context<Self>) {
        if self.settings_page != crate::settings_pages::Page::DeviceKey {
            return;
        }
        let earlier = self.settings.as_ref().is_some_and(|host| host.keys.busy());
        if !earlier {
            self.read_device_key(cx);
        } else if self.key_provider_preflight("read")
            && let Some(host) = &mut self.settings
        {
            host.keys.read_after_earlier_view();
        }
    }

    pub(crate) fn complete_settings_font_enumeration(
        &mut self,
        fonts: Vec<String>,
        cx: &mut Context<Self>,
    ) {
        self.settings_fonts = fonts;
        self.settings_fonts_loading = false;
        cx.notify();
    }

    pub(crate) fn end_settings_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.settings_modal {
            return;
        }
        self.key_ticket = None;
        if let Some(host) = &mut self.settings {
            host.keys.view_open();
            host.erase.leave();
        }
        self.retire_host_entry(cx);
        self.leave_feedback(window, cx);
        self.close_key_rows(cx);
        self.poll_settings(cx);
        self.settings_modal = false;
        self.settings_family.close();
        // Recompute from current live state. No opening-time destination is retained.
        self.refresh_terminal_input();
        if self.refocus_files_sheet(window, cx) {
            // The files sheet was open under Settings.
        } else if self.terminal.open && self.terminal.input.ready {
            self.terminal_focus.focus(window, cx);
            // GPUI focus alone did not give the native text responder back:
            // after Settings closed, keys typed without touching the terminal
            // were lost until a tap (owner device check of 153c583, R7/R8).
            // Ask for it as a tap does (handoff_view.rs).
            self.request_terminal_keyboard(window, "settings-close");
            // The sheet's fence waits for a fresh key press, which a software
            // keyboard never sends; native retirement releases it without a
            // tap (TerminalInput::fence, native_retirement.rs).
            self.request_text_retirement();
        } else {
            self.focus.focus(window, cx);
            // Output on its way in, or a resize: the keys go back with the
            // first frame that says where (`restore_pending_terminal_keys`).
            self.terminal.restore_keys = self.terminal.open;
        }
        window.notify_text_input_changed(self.active_focus());
        cx.notify();
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod production_tests;

#[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
mod observer_qa;
#[cfg(all(target_os = "ios", target_abi = "sim", not(feature = "test-support")))]
mod qa;

#[cfg(test)]
mod preflight_tests;
#[cfg(test)]
mod publication_tests;

#[cfg(test)]
mod publication_reproducers;

#[cfg(test)]
#[path = "settings_sheet/tests/look.rs"]
mod look_tests;
#[cfg(test)]
#[path = "settings_sheet/tests/pictures.rs"]
mod pictures_tests;
#[cfg(test)]
#[path = "settings_sheet/tests/wave_one.rs"]
mod wave_one_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/key_on_open.rs"]
mod key_on_open_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/window_controls.rs"]
mod window_controls_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/close_keys.rs"]
mod close_keys_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/look_choices.rs"]
mod look_choices_tests;

#[cfg(test)]
#[path = "settings_sheet/tests/feel.rs"]
mod feel_tests;
