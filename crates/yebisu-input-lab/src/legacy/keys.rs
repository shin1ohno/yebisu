//! Presses: GPUI hands a KeyDown to the element that has the focus and then
//! to the elements around it. `true` means it was stopped, so UIKit does not
//! type the key.
use yebisu_input::{Mods, Stroke};

use super::{Focus, Handler, Legacy, World};
use crate::{app::Surface, machine::Out};

/// terminal_controls.rs:11-13.
fn is_settings_shortcut(stroke: &Stroke) -> bool {
    stroke.key == "," && stroke.mods.only(Mods::COMMAND)
}

/// cmd-shift-p; cmd-/ is not a key of the lab.
fn is_palette_shortcut(stroke: &Stroke) -> bool {
    stroke.key == "p" && stroke.mods.only(Mods::COMMAND.with(Mods::SHIFT))
}

/// p15_settings_view/editor_view.rs:88-103: a key that types something.
fn is_printable(stroke: &Stroke) -> bool {
    stroke.mods.without(Mods::SHIFT).is_empty()
        && stroke
            .text
            .as_deref()
            .is_some_and(|text| !text.is_empty() && text.chars().all(|ch| !ch.is_control()))
}

impl Legacy {
    pub(super) fn dispatch_key_down(
        &mut self,
        stroke: &Stroke,
        repeat: bool,
        w: &mut World<'_>,
    ) -> bool {
        if self.native.is_some() {
            return self.native_key(stroke, repeat, w);
        }
        // These three have an `on_click` on the element that has the focus.
        let clickable = matches!(self.focus, Focus::Port | Focus::Name | Focus::Path);
        self.clicking =
            (clickable && stroke.key == "enter" && stroke.mods.is_empty()).then_some(self.focus);
        match self.focus {
            // The Host field and the Hosts list have no key listener. UIKit
            // then deletes in the handler (herdr-uikit editing.rs:80-95),
            // which is all a declined Backspace does.
            Focus::App if self.handler == Handler::Smoke && stroke.key == "backspace" => {
                if let Some(hosts) = &mut self.hosts
                    && hosts.host.marked.is_none()
                {
                    let range = hosts.host.before_caret();
                    hosts.host.replace(Some(range), "", false, None);
                    return true;
                }
                false
            }
            Focus::Nobody | Focus::App | Focus::RetiredPalette => false,
            // shell/fit.rs:295-341: the note "Window too small" keeps the
            // terminal's focus and handler, but has no key listener.
            Focus::Terminal if w.app.small => false,
            Focus::Terminal => self.terminal_key_down(stroke, repeat, w),
            Focus::Find => self.find_key(stroke, repeat, w),
            Focus::Palette => self.palette_key(stroke, repeat, w),
            Focus::Port => self.port_key(stroke, w),
            Focus::Name => self.name_key(stroke),
            Focus::Path => self.path_key(stroke, w) || self.settings_key(stroke, repeat, w),
            Focus::Settings => self.settings_key(stroke, repeat, w),
            // new_space.rs:500-506: every key, and Escape closes, held or not.
            Focus::NewSpace => {
                if stroke.key == "escape" {
                    self.close_new_space(w);
                }
                true
            }
        }
    }

    /// Only the terminal and the settings sheet listen for a KeyUp
    /// (terminal_view.rs:455, settings_sheet/view.rs:242). A native field
    /// keeps the release of every key from GPUI
    /// (herdr-uikit window/native_modal/fence.rs).
    pub(super) fn dispatch_key_up(&mut self, key: &str, w: &mut World<'_>) {
        if self.native.is_some() {
            return;
        }
        // The click asks for the keyboard that Return just lowered
        // (name_field.rs:169-174, forward_sheet/field.rs:226-229, p15
        // field.rs:296-301).
        let clicked = self.clicking.take();
        if key == "enter"
            && clicked == Some(self.focus)
            && (self.focus != Focus::Path || self.host_entry_current(w.app))
        {
            w.keyboard();
        }
        match self.focus {
            Focus::Terminal if w.app.small => {}
            Focus::Terminal => self.terminal_key_up(key, w),
            Focus::Settings | Focus::Path => {
                self.consumed.remove(key);
            }
            _ => {}
        }
    }

    /// terminal_controls.rs:281-351. The link card, the native edit commands
    /// and the Herdr prefix are not in the lab.
    fn terminal_key_down(&mut self, stroke: &Stroke, repeat: bool, w: &mut World<'_>) -> bool {
        if is_settings_shortcut(stroke) {
            if !repeat {
                self.begin_settings_modal(w);
                w.out.push(Out::Open(Surface::Settings));
            }
            return true;
        }
        // The modal (Settings or Hosts, A6) consumes every key before any
        // native edit routing below.
        if self.input_modal() {
            self.consumed.insert(stroke.key.clone());
            return true;
        }
        // Search owns input while open.
        if self.find.is_some() {
            return false;
        }
        if self.closing_press_owns(&stroke.key, repeat) {
            return true;
        }
        if self.find_handoff.paused {
            return true;
        }
        // A held closing key is not a fresh gesture that can resume input.
        if repeat && self.input().requires_gesture() {
            return true;
        }
        self.transition(w, |this, w| this.terminal_key_down_inner(stroke, repeat, w))
    }

    /// terminal_controls.rs:352-537.
    fn terminal_key_down_inner(
        &mut self,
        stroke: &Stroke,
        repeat: bool,
        w: &mut World<'_>,
    ) -> bool {
        if self.palette.retiring.is_some()
            && (self.input().requires_gesture() || self.retirement.reason.is_some())
        {
            return true;
        }
        // Only repeats belong to the previous UI-owned press. A new press
        // recovers if its release was lost while another screen had focus.
        if !repeat {
            self.consumed.remove(&stroke.key);
        }
        if repeat && self.consumed.contains(&stroke.key) {
            return true;
        }
        if is_palette_shortcut(stroke) && self.catalog_context_available(w.app) && self.active {
            self.consumed.insert(stroke.key.clone());
            if !repeat && self.toggle_palette(w) && self.palette.is_open() {
                w.out.push(Out::Open(Surface::Palette));
            }
            return true;
        }
        let command = stroke.mods.only(Mods::COMMAND);
        let find = command && stroke.key == "f" && self.catalog_context_available(w.app);
        if command && stroke.key == "v" {
            if !repeat {
                self.start_paste(w);
            }
            self.consumed.insert(stroke.key.clone());
            return true;
        }
        if find {
            // `run_key_command` leaves the press of Find to the release.
            if !repeat {
                self.open_find(w);
                if self.find.is_some() {
                    w.out.push(Out::Open(Surface::Find));
                }
            }
            return true;
        }
        self.refresh_terminal_input(w.app);
        self.sync_handoff(w.app);
        let Some(input) = self.input_mut().key_down(stroke, repeat) else {
            return false;
        };
        self.send_terminal(input, w);
        true
    }

    /// terminal_controls.rs:677-726.
    fn terminal_key_up(&mut self, key: &str, w: &mut World<'_>) {
        if self.end_closing_press(key) {
            return;
        }
        // The SDK refuses a retirement request while a key is held, so a
        // release submits the pending request once more.
        if self.input().requires_gesture() && !self.input_modal() && self.find.is_none() {
            self.request_text_retirement(w);
        }
        if self.input_modal() {
            self.consumed.remove(key);
            return;
        }
        if self.consumed.remove(key) || self.find_handoff.paused {
            return;
        }
        self.refresh_terminal_input(w.app);
        if let Some(release) = self.input_mut().key_up(key) {
            self.send_terminal(release, w);
        }
    }

    /// find/field.rs:165-232.
    fn find_key(&mut self, stroke: &Stroke, repeat: bool, w: &mut World<'_>) -> bool {
        let Some(bar) = &mut self.find else {
            return true; // `retired`
        };
        let marked = bar.field.marked.clone();
        match stroke.key.as_str() {
            "escape" => {
                if !repeat {
                    self.consumed.insert("escape".into());
                    if let Some(marked) = marked {
                        bar.field.replace(Some(marked), "", false, None);
                    } else {
                        // find_view.rs:133-139: the closing press belongs to
                        // the UI through its release.
                        self.find_handoff.closing_press = Some("escape".into());
                        self.close_find(true, w);
                        w.out.push(Out::Gone(Surface::Find));
                    }
                }
                true
            }
            // Next match.
            "enter" if marked.is_none() => true,
            // The clipboard holds nothing a field could take in the lab.
            "a" | "c" | "x" | "v" if stroke.mods.has(Mods::COMMAND) => true,
            "backspace" if marked.is_none() => {
                let range = bar.field.before_caret();
                bar.field.edit_query(Some(range), "", false, None);
                true
            }
            _ => false,
        }
    }

    /// palette/field.rs:205-288.
    fn palette_key(&mut self, stroke: &Stroke, repeat: bool, w: &mut World<'_>) -> bool {
        let Some(session) = &mut self.palette.session else {
            return true; // `retired`
        };
        if !session.native_ready {
            return true;
        }
        let marked = session.field.marked.clone();
        if is_palette_shortcut(stroke) && marked.is_none() {
            if !repeat {
                self.close_palette_by_key(&stroke.key, w);
            }
            return true;
        }
        match stroke.key.as_str() {
            "escape" => {
                if !repeat {
                    self.consumed.insert("escape".into());
                    if let Some(marked) = marked {
                        session.field.replace(Some(marked), "", false, None);
                    } else {
                        self.close_palette_by_key("escape", w);
                    }
                }
                true
            }
            "up" | "down" if marked.is_none() => true,
            "enter" if marked.is_none() => {
                if !repeat {
                    self.activate_palette(w);
                }
                true
            }
            "a" | "c" | "x" | "v" if stroke.mods.has(Mods::COMMAND) => true,
            "backspace" if marked.is_none() => {
                let range = session.field.before_caret();
                session.field.edit_query(Some(range), "", false, None);
                true
            }
            _ => false,
        }
    }

    /// forward_sheet/field.rs:102-139. A held key is not told apart.
    fn port_key(&mut self, stroke: &Stroke, w: &mut World<'_>) -> bool {
        let command = stroke.mods.has(Mods::COMMAND);
        match (command, stroke.key.as_str()) {
            (false, "enter") => self.submit_forward(w),
            (false, "escape") => {
                self.close_forward_sheet(w);
                w.out.push(Out::Gone(Surface::Forward));
            }
            (true, "a" | "v") => {}
            (false, "backspace") => {
                if let Some(port) = &mut self.forward {
                    let range = port.before_caret();
                    port.edit_port(Some(range), "");
                }
            }
            (false, "left") => {
                if let Some(port) = &mut self.forward {
                    port.caret_left();
                }
            }
            (false, "delete" | "right") => {}
            _ => return false,
        }
        true
    }

    /// shell/hosts_sheet/name_field.rs:86-139.
    fn name_key(&mut self, stroke: &Stroke) -> bool {
        let Some(hosts) = &mut self.hosts else {
            return false;
        };
        line_key(&mut hosts.name, stroke)
    }

    /// p15_settings_view/field.rs:159-220. Before the settings sheet sees it.
    fn path_key(&mut self, stroke: &Stroke, w: &World<'_>) -> bool {
        if !self.host_entry_current(w.app) {
            return false;
        }
        let Some(path) = &mut self.path.field else {
            return false;
        };
        if path.marked.is_some() {
            if stroke.key == "escape" {
                path.marked = None;
                return true;
            }
            return false;
        }
        line_key(path, stroke)
    }

    /// settings_sheet/view.rs:229-241.
    fn settings_key(&mut self, stroke: &Stroke, repeat: bool, w: &mut World<'_>) -> bool {
        if self.focus == Focus::Path && self.host_entry_current(w.app) && is_printable(stroke) {
            return false;
        }
        self.consumed.insert(stroke.key.clone());
        if stroke.key == "escape" && !repeat {
            // `settings_escape`; no key confirmation is open.
            self.end_settings_modal(w);
            w.out.push(Out::Gone(Surface::Settings));
        }
        true
    }

    /// shell/key_band/mod.rs:464-568 for the two keys of the lab: Control,
    /// a latch, and a key that is sent. `None` is Control.
    pub(super) fn press_key_band(&mut self, key: Option<&Stroke>, w: &mut World<'_>) {
        // Nobody can press a band that is not on the screen.
        if !self.band_shown(w.app)
            || w.app.small
            || self.native_field_open()
            || self.input_modal()
            || self.find.is_some()
            || self.find_handoff.paused
            || self.focus != Focus::Terminal
        {
            return;
        }
        self.transition(w, |this, w| {
            this.refresh_terminal_input(w.app);
            this.sync_handoff(w.app);
            let Some(destination) = this.input().destination else {
                return;
            };
            let Some(key) = key else {
                this.band.toggle_control(destination);
                return;
            };
            let control = this.band.take(&destination);
            let stroke = Stroke {
                mods: if control { Mods::CONTROL } else { Mods::NONE },
                ..key.clone()
            };
            if let Some(press) = this.input_mut().key_down(&stroke, false) {
                this.send_terminal(press, w);
                if let Some(release) = this.input_mut().key_up(&stroke.key) {
                    this.send_terminal(release, w);
                }
            }
        });
    }
}

/// Name, SSH options and the settings path agree on these keys. Return and
/// Escape lower the software keyboard and keep the focus; what a hardware
/// key does after that depends on UIKit (README.md) and is not modelled.
fn line_key(input: &mut super::text::Input, stroke: &Stroke) -> bool {
    if input.marked.is_some() {
        return false;
    }
    match (stroke.mods.has(Mods::COMMAND), stroke.key.as_str()) {
        (true, "a" | "c" | "x" | "v") => true,
        (false, "backspace") => {
            let range = input.before_caret();
            if !range.is_empty() {
                input.edit_line(Some(range), "", false, None);
            }
            true
        }
        (false, "left") => {
            input.caret_left();
            true
        }
        (false, "delete" | "right" | "enter" | "escape") => true,
        _ => false,
    }
}
