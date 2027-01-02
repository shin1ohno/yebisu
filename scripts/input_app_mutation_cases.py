"""The changes that put past input faults back into the app (see input-app-mutations.py).

A fault is put back in the form it would take now: the code it was in is
often gone."""
from input_mutation_cases import Case

SRC = "crates/yebisu/src/"
APP = SRC + "app.rs"
CONTROLS = SRC + "terminal_controls.rs"
EFFECTS = SRC + "input_port/effects.rs"
KEYBOARD = SRC + "input_port/keyboard.rs"
KEYMAP = SRC + "input_port/keymap.rs"
PALETTE = SRC + "palette/controller.rs"
PASTE = SRC + "input_port/paste.rs"
PORT = SRC + "input_port/mod.rs"

SEARCH_DRAWN = "            .children(self.render_search(window, cx))\n"
PALETTE_DRAWN = "            .children(self.render_palette(window, cx))\n"
# Nothing gives a new view the settings: it encodes keys with its defaults.
NO_SETTINGS = ((SRC + "board.rs", "            next.input.options.option_alt = self.terminal.input.options.option_alt;\n", ""),
               (SRC + "settings_view.rs", "            adopt_view_settings(terminal, &values);\n", "            let _ = (terminal, &values);\n"))

CASES = (
    Case("F03", 1, ((SRC + "actions.rs", "    binding.key = shifted.into();\n", "    let _ = shifted;\n"),)),
    # The clipboard before the setting that gives Command to the terminal.
    Case("F05", 0, ((KEYMAP, "        if self.masked {\n            return Route::Type;\n        }\n        if let Some(command) = clipboard(key, self.herdr_style) {\n            return Route::Run(command);\n        }\n",
                     "        if let Some(command) = clipboard(key, self.herdr_style) {\n            return Route::Run(command);\n        }\n        if self.masked {\n            return Route::Type;\n        }\n"),)),
    Case("F05", 1, ((SRC + "terminal_view.rs", "                    .on_mouse_up_out(\n                        gpui::MouseButton::Left,\n                        cx.listener(|this, _, window, cx| {\n                            if !this.url_card_outside_up() {\n",
                     "                    .on_mouse_up_out(\n                        gpui::MouseButton::Left,\n                        cx.listener(|this, _, window, cx| {\n                            if !this.url_card_outside_up() && !this.is_selecting() {\n"),)),
    Case("F07", 0, ((SRC + "edit_menu.rs", "                EditAction::Paste => self.start_paste(false, cx),\n",
                     "                EditAction::Paste => {\n                    let key = yebisu_input::Stroke::new(\"v\", yebisu_input::Mods::COMMAND);\n                    self.tap_key(&key, window, cx);\n                }\n"),)),
    Case("F08", 0, ((KEYMAP, '        "v" if !held.alt => ', '        "v" => '),)),
    Case("F09", 0, ((PASTE, "                self.send_event(target, ClientPaneInputEvent::Paste(text));\n", "                drop(text);\n"),)),
    Case("F10", 2, ((APP, PALETTE_DRAWN, "            .children(self.render_palette(window, cx).filter(|_| self.terminal.core_mode))\n"),)),
    Case("F11", 0, ((CONTROLS, "            paste: self.terminal_has_keys()\n",
                     "            paste: !self.hardware_keyboard_attached()\n                && self.terminal_has_keys()\n"),)),
    # It is looked at twice: when the state changes, and when the command runs.
    Case("F11", 1, ((SRC + "edit_menu.rs", "now.stamp.is_some() && ticket.scene == *now", "ticket.scene.stamp == now.stamp"),
                    (SRC + "edit_menu.rs", "            || then.selection != now.selection\n", ""))),
    # The end of a paste that was given up tells nobody.
    Case("F12", 0, ((PASTE, "        self.show_unsent(why);\n        cx.notify();\n    }\n\n    /// Drops the content",
                     "        self.show_unsent(why);\n    }\n\n    /// Drops the content"),
                    (EFFECTS, "        cx.notify();\n        for effect in waited", "        for effect in waited"))),
    Case("F15", 3, ((SRC + "handoff.rs", "            self.select_mode = false; // A selection belongs to one destination.\n", ""),)),
    Case("F17", 0, ((CONTROLS, "        if !self.terminal.open || self.place_is_field() {\n", "        if !self.terminal.open {\n"),)),
    Case("F19", 0, ((EFFECTS, "                    self.input_port.later.push(effect)\n", "                    drop(effect)\n"),)),
    Case("F21", 0, ((PORT, "        if self.takes_text() != took {\n", "        if false && self.takes_text() != took {\n"),)),
    Case("F23", 0, ((SRC + "link.rs", "            return Err(crate::Error::InputQueue);\n        }\n        self.pump();\n",
                     "            return Err(crate::Error::InputQueue);\n        }\n        if self.inbox.try_lock().is_ok() {\n            self.pump();\n        }\n"),)),
    # A tap starts a selection, and while there is one the terminal has no cursor.
    Case("F27", 1, ((SRC + "terminal_view.rs", "                                // L66: Command + press on a link opens it and\n",
                     "                                this.handoff.select_mode = true;\n                                // L66: Command + press on a link opens it and\n"),
                    (SRC + "input_target/send.rs", "self.shell.fit.too_small.is_none(),", "self.shell.fit.too_small.is_none() && !self.handoff.select_mode,"))),
    # What it says of a selection takes a line from the terminal.
    Case("F29", 0, ((SRC + "terminal_view.rs", '            .child(\n                div()\n                    .id("terminal-input")',
                     '            .when(self.is_selecting(), |view| view.child(div().h(gpui::px(60.))))\n            .child(\n                div()\n                    .id("terminal-input")'),)),
    Case("F32", 1, ((KEYBOARD, '        Surface::Settings => Some("settings-close"),\n', "        Surface::Settings => None,\n"),)),
    Case("F34", 0, NO_SETTINGS),
    Case("F35", 0, NO_SETTINGS),
    Case("F36", 0, ((APP, PALETTE_DRAWN, "            .children(self.render_palette(window, cx).filter(|_| window.viewport_size().width > gpui::px(900.)))\n"),)),
    Case("F37", 0, ((SRC + "shell/rail/view.rs", "                                this.footer_tap(\n                                    crate::shell::footer::FooterItem::Hosts,\n                                    window,\n                                    cx,\n                                );\n",
                     "                                let _ = window;\n                                this.shell.hosts_sheet.open_list();\n                                cx.notify();\n"),)),
    Case("F38", 1, ((SRC + "actions.rs", "        // A new action replaces an earlier key binding's failure.\n",
                     "        self.input_port.core = Default::default();\n        // A new action replaces an earlier key binding's failure.\n"),)),
    Case("F39", 0, ((APP, SEARCH_DRAWN, "            .children(self.render_search(window, cx).filter(|_| !self.actions.board_hidden))\n"),)),
    Case("F46", 1, ((KEYMAP, "        if is_settings_shortcut(key) {\n", "        if !self.herdr_style && is_settings_shortcut(key) {\n"),)),
    Case("F47", 0, ((SRC + "shell/key_band/mod.rs", "        // Any band key ends an earlier key binding's failure reason (L57).\n",
                     "        if self.top_surface().is_some() {\n            return;\n        }\n        // Any band key ends an earlier key binding's failure reason (L57).\n"),)),
    Case("F49", 1, ((KEYBOARD, "            let switched = switch.is_some() && switch != last.switch;\n", "            let switched = false;\n"),)),
    Case("F50", 0, ((SRC + "find_view.rs", "                let kept = busy.map(drop).and_then(|()| {\n",
                     "                let kept = busy.map(drop).and_then(|()| {\n                    if cfg!(test) {\n                        return Ok(());\n                    }\n"),)),
    Case("F52", 0, ((KEYBOARD, "            || (self.shell.fit.too_small.is_some()\n", "            || (false && self.shell.fit.too_small.is_some()\n"),)),
    Case("F53", 1, ((PALETTE, "        if covered || !self.terminal.open {\n", "        if covered || !self.terminal.live.connected {\n"),)),
    Case("F55", 0, ((SRC + "palette/view.rs", "        let session = self.actions.palette.session.as_ref()?;\n        #[cfg(",
                     "        let session = self.actions.palette.session.as_ref()?;\n        if self.terminal.core_mode {\n            return None;\n        }\n        #[cfg("),)),
    # Asked again with every frame.
    Case("F56", 0, ((KEYBOARD, "            None if at_terminal => last.covered.take(),\n", "            None if at_terminal => last.covered,\n"),)),
    # A new connection takes the text input away from the field above it.
    # The half of it that is in this repository.
    Case("F59", 0, ((SRC + "input_port/wire.rs", "        (modifiers.shift, Mods::SHIFT),\n", ""),)),
)
# The mechanism that broke here is gone, and no order of events can show the
# fault without it. So the mechanism is put back, and MECHANISMS finds it in the
# source: the pattern, how often it may be there, and what it does.
GONE = (
    Case("F20", 0, ((SRC + "input_port/field_paint.rs", "    pub(super) fn paint(\n",
                     "    fn listen(focus: &FocusHandle, handler: RootInputHandler, window: &mut Window, cx: &mut App) {\n        window.handle_input(focus, handler, cx);\n    }\n\n    pub(super) fn paint(\n"),)),
    Case("F58", 0, ((KEYBOARD, "            window.dismiss_virtual_keyboard();\n",
                     "            herdr_uikit::request_native_edit_retirement(window.window_handle());\n            window.dismiss_virtual_keyboard();\n"),)),
)
MECHANISMS = {
    ("F20", 0): (r"\.handle_input\(", 1, "a field has an input handler of its own, and UIKit talks to the one of the last frame"),
    ("F58", 0): (r"request_native_edit_retirement|native_retirement", 0, "the app asks for another text view under the field that has the cursor"),
}
# Mended in a fork, so only the pin can bring them back: the commit that
# mends it, by crate. scripts/tests/test_input_app_mutations.py looks at them.
PINNED = {
    ("F51", 0): ("gpui-pre", "49dfa23"),
    ("F54", 0): ("herdr-uikit", "c2134db"),
}
