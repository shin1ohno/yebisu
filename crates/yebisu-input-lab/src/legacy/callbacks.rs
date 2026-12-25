//! UIKit's text callbacks: input.rs, and the `EntityInputHandler` of each
//! field. GPUI installs the handler of the focused element at the end of a
//! draw; until the next one a callback reaches the old element.
use std::ops::Range;

use super::{
    Focus, Handler, Legacy, World,
    gate::{Facts, Gate},
    terminal,
    text::Input,
};
use crate::app::{App, Link, Surface};

impl Legacy {
    /// The element that registers a handler for the focus as it is
    /// (`window.handle_input` in terminal_view.rs:393, hosts_sheet/view.rs:637,
    /// name_field.rs:191, forward_sheet/field.rs:236, p15 field.rs:308,
    /// find/field.rs:288, palette/field_view.rs:63).
    pub(super) fn focused_handler(&self) -> Handler {
        match self.focus {
            Focus::Terminal => Handler::Smoke,
            Focus::App if self.hosts.is_some() => Handler::Smoke,
            Focus::Name if self.hosts.is_some() => Handler::Name,
            Focus::Port if self.forward.is_some() => Handler::Port,
            Focus::Path if self.path.field.is_some() => Handler::Path,
            Focus::Find if self.find.is_some() => Handler::Find,
            Focus::Palette if self.palette.is_open() => Handler::Palette,
            _ => Handler::None,
        }
    }

    /// input.rs:71-79 `active_focus`.
    fn active_focus(&self) -> Focus {
        if self.terminal_owns_text_input() {
            Focus::Terminal
        } else {
            Focus::App
        }
    }

    /// input.rs:98-128. A frame is pending when the link is up and no frame
    /// came yet (terminal_input.rs:61-76).
    pub(super) fn text_gate(&self, app: &App) -> Gate {
        let focused = self.focus == self.active_focus();
        let hold = (app.link == Link::Dialed || self.view().unframed)
            && !self.input().requires_gesture()
            && self.input().held_until_tap().is_none();
        Gate::decide(Facts {
            settings_modal: self.settings,
            terminal_owns: self.terminal_owns_text_input(),
            find: self.find.is_some() || self.find_handoff.paused,
            focused,
            destination: self.input().accepts(focused),
            hold,
            navigating: self.view().navigating,
            palette: self.palette.is_open(),
        })
    }

    /// What the lab asks. While UIKit's own field is up that one is first
    /// responder, whatever the app's text view would answer.
    pub(super) fn accepts_text_input(&self, app: &App) -> bool {
        self.native.is_some() || self.gate_takes_text(app)
    }

    /// `accepts_text_input` of the installed handler.
    pub(super) fn gate_takes_text(&self, app: &App) -> bool {
        match self.handler {
            Handler::None => false,
            Handler::Smoke => self.text_gate(app).takes_text(),
            Handler::Name => self.focus == Focus::Name,
            Handler::Port => self.focus == Focus::Port,
            Handler::Path => self.focus == Focus::Path && self.host_entry_current(app),
            Handler::Find => match &self.find {
                Some(_) => self.focus == Focus::Find,
                None => self.inherits_retired_field() && self.text_gate(app).takes_text(),
            },
            Handler::Palette => match &self.palette.session {
                Some(_) => self.focus == Focus::Palette,
                None => self.inherits_retired_palette(app) && self.text_gate(app).takes_text(),
            },
        }
    }

    /// `key_surface_now` (shell/key_band/sync.rs:45, bar.rs:39-54): a hardware
    /// keyboard or a native field takes the key band away, and without the
    /// software keyboard there is none.
    pub(super) fn band_shown(&self, app: &App) -> bool {
        !app.hardware && !self.native_field_open() && self.keyboard
    }

    /// The text the handler edits, as `marked_text_range` and
    /// `text_for_range` read it.
    fn edited(&self) -> Option<&Input> {
        if let Some(native) = &self.native {
            return Some(&native.text);
        }
        match self.handler {
            Handler::None => None,
            Handler::Smoke if self.settings => None,
            Handler::Smoke if self.terminal_owns_text_input() => Some(&self.input().composition),
            Handler::Smoke => self.hosts.as_ref().map(|hosts| &hosts.host),
            Handler::Name => self.hosts.as_ref().map(|hosts| &hosts.name),
            Handler::Port => self.forward.as_ref(),
            Handler::Path => self.path.field.as_ref(),
            Handler::Find => self.find.as_ref().map(|bar| &bar.field),
            Handler::Palette => self.palette.session.as_ref().map(|session| &session.field),
        }
    }

    pub(super) fn marked_text(&self) -> String {
        self.edited().map(Input::marked_text).unwrap_or_default()
    }

    pub(super) fn field_text(&self, surface: Surface, field: u8) -> String {
        let text = |input: &Input| input.text.clone();
        match (surface, field) {
            (Surface::Find, _) => self.find.as_ref().map(|bar| text(&bar.field)),
            (Surface::Palette, _) => self
                .palette
                .session
                .as_ref()
                .map(|session| text(&session.field)),
            (Surface::Search | Surface::Rename, _) => self
                .native
                .as_ref()
                .filter(|native| native.surface == surface)
                .map(|native| text(&native.text)),
            (Surface::Hosts, 0) => self.hosts.as_ref().map(|hosts| text(&hosts.host)),
            (Surface::Hosts, _) => self.hosts.as_ref().map(|hosts| text(&hosts.name)),
            (Surface::Forward, _) => self.forward.as_ref().map(text),
            (Surface::Settings, _) => self.path.field.as_ref().map(text),
            (Surface::NewSpace, _) => None,
        }
        .unwrap_or_default()
    }

    /// `replace_text_in_range`. `whole`: UIKit names the marked range.
    pub(super) fn replace_text(&mut self, whole: bool, text: &str, w: &mut World<'_>) {
        let range = whole
            .then(|| self.edited().and_then(|input| input.marked.clone()))
            .flatten();
        self.replace_range(range, text, w);
    }

    fn replace_range(&mut self, range: Option<Range<usize>>, text: &str, w: &mut World<'_>) {
        if let Some(native) = &mut self.native {
            native.insert(range, text);
            return;
        }
        match self.handler {
            Handler::None => {}
            Handler::Smoke => self.smoke_replace(range, text, w),
            Handler::Name => {
                if self.focus == Focus::Name
                    && let Some(hosts) = &mut self.hosts
                {
                    hosts.name.edit_line(range, text, false, None);
                }
            }
            Handler::Port => {
                // forward_sheet/field.rs:82-85: a typed line break submits.
                if self.focus == Focus::Port && text.contains(['\n', '\r']) {
                    self.submit_forward(w);
                } else if self.focus == Focus::Port
                    && let Some(port) = &mut self.forward
                {
                    port.edit_port(range, text);
                }
            }
            Handler::Path => {
                if self.focus == Focus::Path
                    && self.host_entry_current(w.app)
                    && let Some(path) = &mut self.path.field
                {
                    path.edit_line(range, text, false, None);
                }
            }
            Handler::Find => {
                if let Some(bar) = &mut self.find {
                    if self.focus == Focus::Find {
                        bar.field.edit_query(range, text, false, None);
                    }
                } else if self.inherits_retired_field() {
                    self.smoke_replace(range, text, w);
                }
            }
            Handler::Palette => {
                if let Some(session) = &mut self.palette.session {
                    // palette/field.rs:117-121: a line break refuses it all.
                    let one_line = !text.contains(['\r', '\n']);
                    if session.native_ready && self.focus == Focus::Palette && one_line {
                        session.field.edit_query(range, text, false, None);
                    }
                } else if self.inherits_retired_palette(w.app) {
                    self.smoke_replace(range, text, w);
                }
            }
        }
    }

    /// input.rs:186-243.
    fn smoke_replace(&mut self, range: Option<Range<usize>>, text: &str, w: &mut World<'_>) {
        if self.settings || self.focus != self.active_focus() {
            return;
        }
        if !self.terminal_owns_text_input() {
            if let Some(hosts) = &mut self.hosts {
                hosts.host.replace(range, text, false, None);
            }
            return;
        }
        if self.find.is_some() || self.find_handoff.paused {
            return;
        }
        // `handoff.blocks_input()` is false: the lab has no Select mode.
        self.refresh_terminal_input(w.app);
        let composing = self.input().composition.marked.is_some();
        let Some(event) = self.input_mut().replace(range, text) else {
            return;
        };
        // `route_typed` (key_band/mod.rs:408-447) takes nothing: the Herdr
        // prefix style is off by default and the lab latches Control only.
        if composing || !self.band.control || !self.band_shown(w.app) {
            self.send_terminal(event, w);
            return;
        }
        // key_band/mod.rs:318-341: only a single character spends the latch.
        let report_all = self.input().report_all;
        let single = text.chars().count() == 1;
        let events = if single && self.band.take(&event.destination) {
            terminal::latched_input(event, report_all)
        } else {
            [Some(event), None]
        };
        for event in events.into_iter().flatten() {
            self.send_terminal(event, w);
        }
    }

    /// `replace_and_mark_text_in_range` with the caret after the text.
    pub(super) fn mark_text(&mut self, text: &str, w: &mut World<'_>) {
        let end = text.encode_utf16().count();
        self.mark_range(None, text, end, w);
    }

    /// What UIKit reads before the caret.
    pub(super) fn text_before_caret(&self) -> String {
        self.edited().map_or_else(String::new, |input| {
            input.text[..input.byte(input.selected.end)].to_owned()
        })
    }

    /// `delete_in_handler` and `delete_in_marked` (herdr-uikit
    /// text_input/editing.rs:98-124 and 191-211). It also stands for the
    /// syllable that UIKit selects and deletes: the fields that drop the
    /// selection (the port, the path) delete by their own Backspace.
    pub(super) fn erase_text(&mut self, count: usize, w: &mut World<'_>) {
        let Some(input) = self.edited() else {
            return;
        };
        let caret = input.selected.end;
        let selection = !input.selected.is_empty();
        let start = if selection {
            input.selected.start
        } else {
            let before = &input.text[..input.byte(caret)];
            caret
                - before
                    .chars()
                    .rev()
                    .take(count)
                    .map(char::len_utf16)
                    .sum::<usize>()
        };
        if start == caret {
            return;
        }
        let marked = input
            .marked
            .clone()
            .filter(|marked| !selection && marked.start <= start && caret <= marked.end);
        let Some(marked) = marked else {
            self.replace_range(Some(start..caret), "", w);
            return;
        };
        let rest = input.text[input.byte(marked.start)..input.byte(start)].to_owned()
            + &input.text[input.byte(caret)..input.byte(marked.end)];
        if rest.is_empty() {
            self.replace_range(Some(marked), "", w);
        } else {
            let at = start - marked.start;
            self.mark_range(Some(marked), &rest, at, w);
        }
    }

    fn mark_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        caret: usize,
        w: &mut World<'_>,
    ) {
        let selected = Some(caret..caret);
        if let Some(native) = &mut self.native {
            native.mark(range, text);
            return;
        }
        match self.handler {
            Handler::None => {}
            Handler::Smoke => self.smoke_mark(range, text, selected, w),
            Handler::Name => {
                if self.focus == Focus::Name
                    && let Some(hosts) = &mut self.hosts
                {
                    hosts.name.edit_line(range, text, true, selected);
                }
            }
            // forward_sheet/field.rs:300-311: a port does not compose.
            Handler::Port => {
                if self.focus == Focus::Port
                    && let Some(port) = &mut self.forward
                {
                    port.edit_port(range, text);
                }
            }
            Handler::Path => {
                if self.focus == Focus::Path
                    && self.host_entry_current(w.app)
                    && let Some(path) = &mut self.path.field
                {
                    path.edit_line(range, text, true, selected);
                }
            }
            Handler::Find => {
                if let Some(bar) = &mut self.find {
                    if self.focus == Focus::Find {
                        bar.field.edit_query(range, text, true, selected);
                    }
                } else if self.inherits_retired_field() {
                    self.smoke_mark(range, text, selected, w);
                }
            }
            Handler::Palette => {
                if let Some(session) = &mut self.palette.session {
                    if session.native_ready && self.focus == Focus::Palette {
                        session.field.edit_query(range, text, true, selected);
                    }
                } else if self.inherits_retired_palette(w.app) {
                    self.smoke_mark(range, text, selected, w);
                }
            }
        }
    }

    /// input.rs:244-294.
    fn smoke_mark(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        w: &mut World<'_>,
    ) {
        if self.settings {
            return;
        }
        if self.focus != self.active_focus() {
            if self.terminal_owns_text_input() {
                self.input_mut().refuse_mark(text);
            }
            return;
        }
        if !self.terminal_owns_text_input() {
            if let Some(hosts) = &mut self.hosts {
                hosts.host.replace(range, text, true, selected);
            }
            return;
        }
        if self.find.is_some() || self.find_handoff.paused {
            return;
        }
        self.refresh_terminal_input(w.app);
        self.input_mut().mark(text, selected);
    }
}
