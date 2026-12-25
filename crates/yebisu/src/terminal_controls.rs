use crate::shell::text_size::TextPoints as _;
use crate::{app::Smoke, settings_pages::toolbar_sync::ToolbarSetting};
use gpui::{AnyElement, Context, Window, div, prelude::*, rgb};
use yebisu_input::{Dest, Place};

impl Smoke {
    pub(crate) fn publish_native_edits(&mut self, window: &Window) {
        self.check_field_menu(window);
        let availability = match self.edit_menu.field {
            Some(_) => self.field_edits(),
            None => self.native_edit_availability(),
        };
        self.edit_menu_check(window);
        self.edit_menu
            .presenter
            .publish(window.window_handle(), availability);
    }

    pub(crate) fn native_edit_availability(&mut self) -> Option<crate::edit_menu::Availability> {
        self.sync_handoff();
        // While a field has the cursor, publish no window-wide policy: the
        // terminal's explicit Edit policy (Cut only with a terminal
        // selection) would otherwise refuse the field's own Cut, Copy and
        // Paste, and the SDK's default text-input rules apply instead.
        if !self.terminal.open || self.place_is_field() {
            return None;
        }
        let focused = self.terminal_has_keys()
            && self.terminal.navigating.is_none()
            && !self.terminal.reconnect.suspended
            && self.handoff.stamp.is_some();
        let copy = focused
            && self
                .handoff
                .selection
                .as_ref()
                .and_then(crate::handoff::Selection::text)
                .is_some();
        Some(crate::edit_menu::Availability {
            copy,
            // Preserve D3: Cut copies terminal cells without deleting them.
            cut: copy,
            paste: self.terminal_has_keys()
                && matches!(self.input_port.core.place(), Place::Terminal(_))
                && !self.input_port.pastes.busy(),
            // D3 has no terminal Select All implementation.
            select_all: false,
        })
    }

    /// Whether a text field has the cursor.
    fn place_is_field(&self) -> bool {
        self.input_port.is_foreign() || matches!(self.input_port.core.place(), Place::Field(_))
    }

    /// The status sits in the toolbar's wrapping row (terminal_view.rs): a
    /// longer text moves onto a second row and shrinks the terminal, and that
    /// resize clears a selection. PR 40's "Selection active · press a terminal
    /// key or turn Select off to type" did so the moment a selection began
    /// (SH1-152 Simulator check, CI run 44048410658: 407 to 373 px).
    pub(crate) fn terminal_status(&self) -> String {
        if let Some(status) = &self.actions.key_status
            && status.current(&self.terminal, self.board.selection)
        {
            return status.text.clone();
        }
        if let Some(reason) = self.rename_ended() {
            return format!("{reason} · press Return or tap the terminal to type there");
        }
        if self.terminal.live.connected
            && matches!(self.input_port.core.world().dest, Dest::Expected(_))
        {
            return "Switching… · typing waits for it".into();
        }
        if self.terminal.navigating.is_some() {
            return "Navigating…".into();
        }
        if self.terminal.live.status.is_empty() {
            return "Connecting…".into();
        }
        self.terminal.live.status.clone()
    }

    /// Runs a shortcut's command. `herdr` is a Herdr prefix style key binding.
    pub(crate) fn run_key_command(
        &mut self,
        command: sheprd_commands::Command,
        herdr: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use sheprd_commands::Command;
        match command {
            Command::Keybinds => {
                if let Err(error) = if herdr {
                    self.toggle_palette_from_prefix(window, cx)
                } else {
                    self.toggle_palette(window, cx)
                } {
                    self.terminal.live.status = error.to_string();
                }
            }
            Command::Find => self.open_find(window, cx),
            _ => {
                // A live update replaces the live status at once, so the
                // reason stays visible until the next key (L57).
                let failure = self.run_shortcut(command, herdr, window, cx).err();
                self.actions.key_status = failure.map(|error| {
                    crate::actions::KeyStatus::new(
                        format!("{}: {error}", command_name(command)),
                        &self.terminal,
                        self.board.selection,
                    )
                });
            }
        }
        cx.notify();
    }

    /// A Herdr binding is not an iPad ⌘ shortcut. Terminal priority with
    /// Command as Control gives ⌘ keys to the terminal, so the OS menu rows
    /// are unavailable then (native_menus.rs `catalog_rows`); that must not
    /// refuse a Herdr chord, which holds no ⌘ (L57: ctrl+a c swallowed c and
    /// created no tab). The focus requirement still applies.
    fn run_shortcut(
        &mut self,
        command: sheprd_commands::Command,
        herdr: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> crate::Result<()> {
        if !herdr {
            return self.run_catalog_command(command, None, window.is_window_active(), window, cx);
        }
        if !window.is_window_active() {
            return Err(crate::Error::NativeMenu("inactive terminal focus"));
        }
        self.run_action(command)
    }

    pub(crate) fn input_options(&self, cx: &mut Context<Self>) -> AnyElement {
        let options = &self.terminal.input.options;
        div()
            .flex()
            .flex_wrap()
            .gap_2()
            .px_4()
            .text_points(crate::shell::style::text::NAME)
            .child(
                div()
                    .id("option-mode")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if options.option_alt {
                        "Option: Alt"
                    } else {
                        "Option: Native"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The view may still hold a new host's defaults.
                        this.sync_input_settings();
                        this.terminal.input.options.option_alt ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("command-mode")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if options.command_control {
                        "Command: Ctrl"
                    } else {
                        "Command: Local"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The view may still hold a new host's defaults.
                        this.sync_input_settings();
                        this.terminal.input.options.command_control ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("shortcut-priority")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if self.actions.terminal_priority {
                        "Shortcuts: Terminal priority"
                    } else {
                        "Shortcuts: App priority"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.actions.terminal_priority ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("anchor-mode")
                    .p_2()
                    .bg(rgb(0x3b4252))
                    .child(if options.caret_anchor {
                        "Candidate: Caret"
                    } else {
                        "Candidate: Clause"
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        // The view may still hold a new host's defaults.
                        this.sync_input_settings();
                        this.terminal.input.options.caret_anchor ^= true;
                        this.toolbar_setting_changed(ToolbarSetting::InputOptions, cx);
                        cx.notify();
                    })),
            )
            .into_any_element()
    }
}

impl Smoke {
    // Deterministic Simulator adapter exercise; never compiled into device UI.
    pub(crate) fn input_qa_controls(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        #[cfg(all(target_os = "ios", target_abi = "sim"))]
        if std::env::var_os("YEBISU_INPUT_QA").is_some() {
            use gpui::EntityInputHandler;
            return Some(
                div()
                    .flex()
                    .gap_4()
                    .px_4()
                    .child(
                        div()
                            .id("qa-mark")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA mark")
                            .children(crate::qa_ax::mark(crate::qa_ax::ids::BAND_MARK, "QA mark"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.input_port.focus.focus(window, cx);
                                this.replace_and_mark_text_in_range(
                                    None,
                                    "かな😀変換",
                                    Some(2..4),
                                    window,
                                    cx,
                                );
                            })),
                    )
                    .child(
                        div()
                            .id("qa-commit")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA commit")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::BAND_COMMIT,
                                "QA commit",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.replace_text_in_range(None, "かな😀変換", window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("qa-delete")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA delete")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::BAND_DELETE,
                                "QA delete",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                let selected =
                                    this.selected_text_range(false, window, cx).map(|s| s.range);
                                this.replace_text_in_range(selected, "", window, cx);
                            })),
                    )
                    .child(
                        div()
                            .id("qa-cancel")
                            .p_2()
                            .bg(rgb(0x3b4252))
                            .child("QA cancel")
                            .children(crate::qa_ax::mark(
                                crate::qa_ax::ids::BAND_CANCEL,
                                "QA cancel",
                            ))
                            .on_click(cx.listener(|this, _, window, cx| {
                                // UIKit control_input's composing Esc callback.
                                let marked = this.marked_text_range(window, cx);
                                this.replace_text_in_range(marked, "", window, cx);
                            })),
                    )
                    .into_any_element(),
            );
        }
        let _ = cx;
        None
    }
}

#[cfg(test)]
#[path = "terminal_controls_tests.rs"]
mod tests;

fn command_name(command: sheprd_commands::Command) -> String {
    sheprd_commands::COMMANDS
        .iter()
        .find(|info| info.command == command)
        .map_or_else(|| format!("{command:?}"), crate::i18n::command)
}
