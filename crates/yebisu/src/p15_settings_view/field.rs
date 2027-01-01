//! A local, single-line path input with retired callbacks fenced at the field.
use crate::{
    app::Smoke,
    input::Input,
    shell::style::{color, metric, radius, text},
};
use gpui::{prelude::*, *};
use std::ops::Range;

#[derive(Clone, Debug)]
pub(super) enum FieldEvent {
    Changed(String, bool),
    Invalid,
}

pub(crate) struct PathField {
    input: Input,
    owner: Option<WeakEntity<Smoke>>,
    focus: FocusHandle,
    enabled: bool,
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    window: Option<AnyWindowHandle>,
    layout: Option<(ShapedLine, Bounds<Pixels>)>,
}
impl EventEmitter<FieldEvent> for PathField {}

impl PathField {
    pub(super) fn new(owner: Option<WeakEntity<Smoke>>, cx: &mut Context<Self>) -> Self {
        Self {
            input: Input::default(),
            owner,
            focus: cx.focus_handle(),
            enabled: true,
            #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
            window: None,
            layout: None,
        }
    }
    fn live(&self, cx: &App) -> bool {
        self.enabled
            && match &self.owner {
                Some(owner) => owner
                    .upgrade()
                    .is_some_and(|owner| owner.read(cx).host_entry_current()),
                None => cfg!(test),
            }
    }
    pub(super) fn set_text(&mut self, value: String, cx: &mut Context<Self>) {
        self.input.set_text(value);
        self.layout = None;
        cx.notify();
    }
    pub(super) fn retire(&mut self, cx: &mut Context<Self>) {
        self.enabled = false;
        self.input.marked = None;
        self.layout = None;
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        self.schedule_retired_probe(cx);
        cx.notify();
    }
    #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
    fn schedule_retired_probe(&self, cx: &mut Context<Self>) {
        use std::sync::atomic::{AtomicBool, Ordering};
        static SCHEDULED: AtomicBool = AtomicBool::new(false);
        if !super::entry_fixture_enabled()
            || std::env::var_os("YEBISU_P15_ENTRY_LATE_QA").is_none()
            || SCHEDULED.swap(true, Ordering::AcqRel)
        {
            return;
        }
        let Some(window) = self.window else {
            super::qa::record_late(3);
            return;
        };
        let entity = cx.entity();
        cx.defer(move |cx| {
            let result = window.update(cx, |_, window, cx| {
                entity.update(cx, |field, cx| {
                    let after_close = field
                        .owner
                        .as_ref()
                        .and_then(WeakEntity::upgrade)
                        .is_some_and(|owner| !owner.read(cx).settings_modal);
                    if !after_close {
                        super::qa::record_late(3);
                        return;
                    }
                    let before = field.input.text.clone();
                    field.replace_and_mark_text_in_range(
                        None,
                        "P15ENTRY-stale-mark",
                        Some(0..1),
                        window,
                        cx,
                    );
                    field.replace_text_in_range(None, "P15ENTRY-stale-commit", window, cx);
                    let accepted = field.input.text != before || field.input.marked.is_some();
                    super::qa::record_late(if accepted { 2 } else { 1 });
                    cx.notify();
                });
            });
            if result.is_err() {
                super::qa::record_late(3);
            }
            crate::qa_ax::request_frame();
        });
    }
    pub(super) fn text(&self) -> &str {
        &self.input.text
    }
    pub(super) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }
    pub(super) fn marked(&self) -> bool {
        self.input.marked.is_some()
    }
    fn edit(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text_input(window, cx) {
            return;
        }
        if text == "\n" || text == "\r" {
            window.dismiss_virtual_keyboard();
            return;
        }
        if text.contains(['\r', '\n']) {
            cx.emit(FieldEvent::Invalid);
            return;
        }
        let chosen = match range.as_ref().or(self.input.marked.as_ref()) {
            Some(range) => range,
            None => &self.input.selected,
        };
        let start = self.input.byte(chosen.start);
        let end = self.input.byte(chosen.end.max(chosen.start));
        if self.input.text.len() - (end - start) + text.len() > 4096 {
            cx.emit(FieldEvent::Invalid);
            return;
        }
        self.input.replace(range, text, marked, selected);
        self.layout = None;
        cx.emit(FieldEvent::Changed(
            self.input.text.clone(),
            self.input.marked.is_some(),
        ));
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_text_input(window, cx) {
            return;
        }
        let key = event.keystroke.key.as_str();
        if self.input.marked.is_some() {
            if key == "escape" {
                self.input.marked = None;
                cx.emit(FieldEvent::Changed(self.input.text.clone(), false));
                cx.notify();
                cx.stop_propagation();
                window.prevent_default();
            }
            return;
        }
        let mut range = self.input.selected.clone();
        match (event.keystroke.modifiers.platform, key) {
            (true, "a") => self.input.selected = 0..self.input.text.encode_utf16().count(),
            (true, "c" | "x") if !range.is_empty() => {
                let text =
                    &self.input.text[self.input.byte(range.start)..self.input.byte(range.end)];
                check_tap!(@copying(yebisu_check::event::Field::SettingsFile, text));
                cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                if key == "x" {
                    self.edit(Some(range), "", false, None, window, cx);
                }
            }
            (true, "v") => {
                let read = cx.read_from_clipboard().and_then(|item| item.text());
                check_tap!(@pasted_text("settings_path", read.as_deref()));
                if let Some(text) = read {
                    self.edit(None, &text, false, None, window, cx);
                }
            }
            (false, "backspace" | "delete" | "left" | "right") => {
                let before = self.input.text[..self.input.byte(range.start)]
                    .chars()
                    .next_back()
                    .map_or(0, char::len_utf16);
                let after = self.input.text[self.input.byte(range.end)..]
                    .chars()
                    .next()
                    .map_or(0, char::len_utf16);
                if range.is_empty() {
                    if matches!(key, "left" | "backspace") {
                        range.start = range.start.saturating_sub(before);
                    } else {
                        range.end += after;
                    }
                }
                match key {
                    "left" => self.input.selected = range.start..range.start,
                    "right" => self.input.selected = range.end..range.end,
                    _ if !range.is_empty() => self.edit(Some(range), "", false, None, window, cx),
                    _ => {}
                }
            }
            (false, "enter" | "escape") => window.dismiss_virtual_keyboard(),
            _ => return,
        }
        window.notify_text_input_changed(&self.focus);
        cx.notify();
        cx.stop_propagation();
        window.prevent_default();
    }
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        check_tap!(@form("settings_path", &self.input));
        let focused = self.focus.is_focused(window);
        let placeholder = self.input.text.is_empty() && !focused;
        let (label, ink) = if placeholder {
            ("Absolute file path", color::MUTED)
        } else {
            (self.input.text.as_str(), color::TEXT)
        };
        let line = window.text_system().shape_line(
            label.into(),
            crate::shell::text_size::drawn(text::BASE),
            &[TextRun {
                len: label.len(),
                font: window.text_style().font(),
                color: rgb(ink).into(),
                background_color: None,
                underline: None,
                strikethrough: None,
            }],
            None,
        );
        let caret = line.x_for_index(self.input.byte(self.input.selected.end));
        let offset = if focused {
            (caret + px(1.) - bounds.size.width).max(px(0.))
        } else {
            px(0.)
        };
        let text_bounds = Bounds::new(bounds.origin - point(offset, px(0.)), bounds.size);
        if focused {
            let start = line.x_for_index(self.input.byte(self.input.selected.start));
            window.paint_quad(fill(
                Bounds::new(
                    point(text_bounds.left() + start.min(caret), bounds.top() + px(9.)),
                    size(
                        (caret - start).abs().max(px(1.)),
                        bounds.size.height - px(18.),
                    ),
                ),
                rgb(color::ACCENT),
            ));
        }
        let _ = line.paint(
            text_bounds.origin,
            bounds.size.height,
            TextAlign::Left,
            None,
            window,
            cx,
        );
        self.layout = (!placeholder).then_some((line, text_bounds));
    }
}

impl Render for PathField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(all(target_os = "ios", target_abi = "sim", feature = "test-support"))]
        {
            self.window = Some(window.window_handle());
        }
        #[cfg(not(all(target_os = "ios", target_abi = "sim", feature = "test-support")))]
        let _ = window;
        let entity = cx.entity();
        div()
            .id("host-settings-path")
            .debug_selector(|| "host-settings-path".into())
            .track_focus(&self.focus)
            .h(px(44.))
            .px(px(metric::INSET))
            .rounded(px(radius::CONTROL))
            .border_1()
            .border_color(rgb(color::RAISED))
            .bg(rgb(color::BACKGROUND))
            .overflow_hidden()
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SETTINGS_HOST_FILE_PATH,
                "Settings file path",
            ))
            .children(check_part!("settings.path", none(), None))
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.live(cx) {
                    this.focus.focus(window, cx);
                    window.request_virtual_keyboard();
                }
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, cx| this.paint(bounds, window, cx));
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for PathField {
    fn accepts_text_input(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let takes = self.live(cx) && self.focus.is_focused(window);
        check_tap!(@accepts(yebisu_check::event::Field::SettingsFile, takes));
        takes
    }
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<String> {
        if !self.live(cx) {
            *actual = None;
            return None;
        }
        let start = self.input.byte(range.start);
        let end = self.input.byte(range.end.max(range.start));
        *actual = Some(
            self.input.text[..start].encode_utf16().count()
                ..self.input.text[..end].encode_utf16().count(),
        );
        Some(self.input.text[start..end].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        if !self.live(cx) {
            return None;
        }
        Some(UTF16Selection {
            range: self.input.selected.clone(),
            reversed: false,
        })
    }
    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        if !self.live(cx) {
            return None;
        }
        Some(self.input.text.encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        if self.live(cx) {
            self.input.marked.clone()
        } else {
            None
        }
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.live(cx) {
            self.input.marked = None;
            cx.emit(FieldEvent::Changed(self.input.text.clone(), false));
            cx.notify();
        }
    }
    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        check_tap!(@typing(yebisu_check::event::Field::SettingsFile, text, &self.input));
        self.edit(range, text, false, None, window, cx);
        check_tap!(@typed(&self.input));
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        check_tap!(@marking(
            yebisu_check::event::Field::SettingsFile,
            text,
            selected.as_ref(),
            &self.input
        ));
        self.edit(range, text, true, selected, window, cx);
        check_tap!(@marked(&self.input));
    }
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        if !self.live(cx) {
            return None;
        }
        let (line, bounds) = self.layout.as_ref()?;
        let start = line.x_for_index(self.input.byte(range.start));
        let end = line.x_for_index(self.input.byte(range.end.max(range.start)));
        Some(Bounds::new(
            bounds.origin + point(start.min(end), px(0.)),
            size((end - start).abs().max(px(1.)), bounds.size.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if !self.live(cx) {
            return None;
        }
        let (line, bounds) = self.layout.as_ref()?;
        let index = line.closest_index_for_x(point.x - bounds.left());
        Some(self.input.text.get(..index)?.encode_utf16().count())
    }
}

#[cfg(all(test, not(target_os = "ios")))]
#[path = "field_tests.rs"]
mod tests;
