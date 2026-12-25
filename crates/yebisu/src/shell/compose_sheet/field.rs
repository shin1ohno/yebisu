//! The message field: several lines, with its own focus, marked text and
//! caret. The text and its rules are in `yebisu_parity::compose::Composer`,
//! which a new terminal frame never touches.
use super::lines::{Lines, Shape};
use crate::shell::{
    style::{color, metric, radius, text, tint},
    text_size::drawn,
};
use gpui::{prelude::*, *};
use std::ops::Range;
use yebisu_parity::compose::{Composer, EditKey, Effect, Msg};

/// The text size of the field: 16 pt, as iPadOS writes messages.
const FONT_SIZE: f32 = 16.;
const LINE_HEIGHT: f32 = 22.;
pub(crate) const PADDING: f32 = metric::SMALL_INSET;
pub(crate) const MIN_ROWS: f32 = 3.;
pub(crate) const MAX_ROWS: f32 = 12.;
pub(crate) const PLACEHOLDER: &str = "Write a message";
/// How wide a selected line end is.
const LINE_END: f32 = 6.;

/// What the field asks of the sheet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FieldEvent {
    Effect(Effect),
    /// Paste: the sheet reads the clipboard, which can hold an image.
    Paste,
}

pub(crate) struct ComposeField {
    composer: Composer,
    focus: FocusHandle,
    lines: Lines,
    font: Option<Font>,
    /// Where the text was painted last, in the window.
    painted: Option<Bounds<Pixels>>,
    scroll: ScrollHandle,
    /// The text changed while no window was at hand.
    stale: bool,
    /// Where Up and Down want the caret, while they follow each other.
    column: Option<Pixels>,
    /// The most rows that fit now (`set_room`).
    room: f32,
    /// The IME still composed when the sheet was sent or closed.
    composed: bool,
    /// The key of the KeyDown that is handled now.
    pressed: Option<String>,
    /// The key that sent or closed the sheet, and can still be down.
    ended_by: Option<String>,
}

impl EventEmitter<FieldEvent> for ComposeField {}

/// The bytes of a UTF-16 range.
fn bytes(composer: &Composer, range: &Range<usize>) -> Range<usize> {
    let editor = composer.editor();
    let end = editor.text_in(&(0..range.end.max(range.start))).1.len();
    let inside = editor.text_in(range).1.len();
    end - inside..end
}

fn units(text: &str) -> usize {
    text.encode_utf16().count()
}

impl ComposeField {
    pub(super) fn new(composer: Composer, cx: &mut Context<Self>) -> Self {
        Self {
            composer,
            focus: cx.focus_handle(),
            lines: Lines::default(),
            font: None,
            painted: None,
            scroll: ScrollHandle::new(),
            stale: true,
            column: None,
            room: MAX_ROWS,
            composed: false,
            pressed: None,
            ended_by: None,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    pub(super) fn composed(&self) -> bool {
        self.composed
    }

    /// The key that sent or closed the sheet; `None` for a tap.
    pub(super) fn ended_by(&self) -> Option<&str> {
        self.ended_by.as_deref()
    }

    pub(crate) fn composer(&self) -> &Composer {
        &self.composer
    }

    pub(super) fn composer_mut(&mut self) -> &mut Composer {
        &mut self.composer
    }

    /// Takes a message and tells UIKit that the text can be different.
    pub(crate) fn update(&mut self, msg: Msg, window: &mut Window, cx: &mut Context<Self>) {
        self.take(msg, cx);
        self.settle(window);
    }

    /// Takes a message from a worker; the next frame lays the text out.
    pub(crate) fn take(&mut self, msg: Msg, cx: &mut Context<Self>) {
        self.column = None;
        let composes = self.composer.view().marked.is_some();
        for effect in self.composer.update(msg) {
            if matches!(effect, Effect::Send | Effect::Close) {
                self.composed = composes;
                self.ended_by = self.pressed.clone();
            }
            cx.emit(FieldEvent::Effect(effect));
        }
        self.stale = true;
        cx.notify();
    }

    /// Lays changed text out, shows the caret and tells UIKit.
    fn settle(&mut self, window: &mut Window) {
        if !std::mem::take(&mut self.stale) {
            return;
        }
        let shape = self.lines.shape();
        if self.font.is_some() && shape.width > px(0.) {
            self.lay_out(shape, window);
            self.show_caret();
        }
        window.notify_text_input_changed(&self.focus);
    }

    fn lay_out(&mut self, shape: Shape, window: &Window) {
        let Some(font) = self.font.clone() else {
            return;
        };
        let view = self.composer.view();
        let underlined: Vec<_> = [&view.marked, &view.provisional]
            .into_iter()
            .flatten()
            .map(|range| bytes(&self.composer, range))
            .collect();
        let system = window.text_system().clone();
        self.lines
            .update(view.text, &underlined, shape, |line, underlined| {
                let runs = runs(line.len(), underlined, &font);
                // A font that fails draws nothing, and the text stays.
                system
                    .shape_text(line, shape.font_size, &runs, Some(shape.width), None)
                    .ok()
                    .and_then(|mut lines| lines.pop())
                    .unwrap_or_default()
            });
    }

    /// The caret, or the moving end of the selection, as a byte.
    fn head(&self) -> usize {
        let view = self.composer.view();
        let at = if view.reversed {
            view.selected.start
        } else {
            view.selected.end
        };
        bytes(&self.composer, &(at..at)).start
    }

    /// Scrolls so that the row of the caret can be seen.
    fn show_caret(&self) {
        let caret = self.lines.caret(self.head());
        let rows = self.rows() * self.lines.shape().line_height;
        let mut offset = self.scroll.offset();
        if caret.top() + offset.y < px(0.) {
            offset.y = -caret.top();
        } else if caret.bottom() + offset.y > rows {
            offset.y = rows - caret.bottom();
        }
        self.scroll.set_offset(offset);
    }

    /// The sheet has room for this many rows. With fewer of them, as when the
    /// keyboard comes up, the caret stays in view.
    pub(super) fn set_room(&mut self, rows: f32) {
        if std::mem::replace(&mut self.room, rows) > rows {
            self.show_caret();
        }
    }

    /// How many rows the field shows.
    fn rows(&self) -> f32 {
        let line = self.lines.shape().line_height;
        let rows = if line > px(0.) {
            self.lines.height() / line
        } else {
            0.
        };
        rows.clamp(MIN_ROWS, MAX_ROWS).min(self.room.max(1.))
    }

    fn select(
        &mut self,
        from: usize,
        to: usize,
        extend: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let view = self.composer.view();
        let anchor = match (extend, view.reversed) {
            (false, _) => from,
            (true, true) => view.selected.end,
            (true, false) => view.selected.start,
        };
        let msg = Msg::Select {
            range: anchor.min(to)..anchor.max(to),
            reversed: to < anchor,
        };
        self.update(msg, window, cx);
    }

    /// The UTF-16 offset nearest to a point of the window.
    fn offset_at(&self, at: Point<Pixels>) -> Option<usize> {
        let byte = self.lines.nearest(at - self.painted?.origin);
        Some(units(self.composer.view().text.get(..byte)?))
    }

    fn press(&mut self, event: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        self.focus.focus(window, cx);
        window.request_virtual_keyboard();
        let Some(at) = self.offset_at(event.position) else {
            return;
        };
        match event.click_count {
            0 | 1 => self.select(at, at, event.modifiers.shift, window, cx),
            2 => {
                let word = self.composer.editor().word_at(at);
                self.select(word.start, word.end, false, window, cx);
            }
            _ => self.update(Msg::SelectAll, window, cx),
        }
    }

    fn drag(&mut self, event: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        // A finger scrolls; a mouse or a trackpad selects.
        if event.pressed_button == Some(MouseButton::Left)
            && self.focus.is_focused(window)
            && let Some(at) = self.offset_at(event.position)
        {
            self.select(at, at, true, window, cx);
        }
    }

    fn copy(&self, cx: &mut Context<Self>) {
        let text = self.composer.editor().selected_text();
        if !text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
        }
    }

    fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copy(cx);
        let msg = Msg::Insert {
            range: Some(self.composer.editor().selected()),
            text: String::new(),
        };
        self.update(msg, window, cx);
    }

    /// Up or Down by one drawn row; past the first or last row, to the end.
    fn step_row(&mut self, up: bool, extend: bool, window: &mut Window, cx: &mut Context<Self>) {
        let caret = self.lines.caret(self.head());
        let column = self.column.unwrap_or(caret.left());
        let height = self.lines.shape().line_height;
        let y = if up {
            caret.top() - height / 2.
        } else {
            caret.bottom() + height / 2.
        };
        let byte = self.lines.nearest(point(column, y));
        let to = self.composer.view().text.get(..byte).map_or(0, units);
        self.select(to, to, extend, window, cx);
        self.column = Some(column);
    }

    pub(crate) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pressed = Some(event.keystroke.key.clone());
        if self.run_key(event, window, cx) {
            cx.stop_propagation();
            window.prevent_default();
        }
        self.pressed = None;
    }

    /// True when the key is done; text and the keys of an IME stay with UIKit.
    fn run_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        #[cfg(target_os = "ios")]
        if let Some(action) = herdr_uikit::native_edit_action() {
            match action {
                herdr_uikit::NativeEditAction::Copy => self.copy(cx),
                herdr_uikit::NativeEditAction::Cut => self.cut(window, cx),
                herdr_uikit::NativeEditAction::Paste => cx.emit(FieldEvent::Paste),
                herdr_uikit::NativeEditAction::SelectAll => {
                    self.update(Msg::SelectAll, window, cx);
                }
            }
            return true;
        }
        let keystroke = &event.keystroke;
        let (command, option) = (keystroke.modifiers.platform, keystroke.modifiers.alt);
        let extend = keystroke.modifiers.shift;
        let key = keystroke.key.as_str();
        if command && key == "enter" {
            if !event.is_held {
                self.send(window, cx);
            }
            return true;
        }
        // The chords of `Input::line_edit`, which the other fields have.
        if keystroke.modifiers.control
            && keystroke.modifiers.number_of_modifiers() == 1
            && let Some(edit) = self.composer.editor().control_key(key)
        {
            let extend = false;
            self.update(Msg::Key { key: edit, extend }, window, cx);
            return true;
        }
        // Return, Escape and the arrows belong to an open composition.
        if self.composer.view().marked.is_some() || keystroke.modifiers.control {
            return false;
        }
        let edit = match (key, command, option) {
            ("backspace", true, _) => EditKey::RemoveLine,
            ("backspace", _, true) => EditKey::RemoveWord,
            ("backspace", ..) => EditKey::Backspace,
            ("delete", ..) => EditKey::Delete,
            ("left", true, _) | ("home", ..) => EditKey::Home,
            ("right", true, _) | ("end", ..) => EditKey::End,
            ("left", _, true) => EditKey::WordLeft,
            ("right", _, true) => EditKey::WordRight,
            ("left", ..) => EditKey::Left,
            ("right", ..) => EditKey::Right,
            ("up", true, _) => EditKey::Top,
            ("down", true, _) => EditKey::Bottom,
            ("up" | "down", ..) => {
                self.step_row(key == "up", extend, window, cx);
                return true;
            }
            // Return, also with Shift or Option, is a new line in here.
            ("enter", ..) => {
                self.insert(None, "\n", window, cx);
                return true;
            }
            ("escape", ..) => {
                if !event.is_held {
                    self.update(Msg::Close, window, cx);
                }
                return true;
            }
            ("a", true, _) => {
                self.update(Msg::SelectAll, window, cx);
                return true;
            }
            ("z", true, _) => {
                let msg = if extend { Msg::Redo } else { Msg::Undo };
                self.update(msg, window, cx);
                return true;
            }
            ("c", true, _) => {
                self.copy(cx);
                return true;
            }
            ("x", true, _) => {
                self.cut(window, cx);
                return true;
            }
            ("v", true, _) => {
                cx.emit(FieldEvent::Paste);
                return true;
            }
            _ => return false,
        };
        self.update(Msg::Key { key: edit, extend }, window, cx);
        true
    }

    /// Send, or Send again after a send that nobody knows the end of.
    pub(crate) fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let msg = if self.composer.view().send_again {
            Msg::SendAgain
        } else {
            Msg::Send
        };
        self.update(msg, window, cx);
    }

    fn insert(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.to_owned();
        self.update(Msg::Insert { range, text }, window, cx);
    }

    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let shape = Shape {
            width: bounds.size.width,
            font_size: drawn(FONT_SIZE),
            line_height: px(LINE_HEIGHT),
        };
        let font = window.text_style().font();
        if self.lines.shape() != shape || self.font.as_ref() != Some(&font) {
            // A width of zero draws every line again with the new font.
            self.lines
                .update("", &[], Shape::default(), |_, _| WrappedLine::default());
            self.font = Some(font);
            self.lay_out(shape, window);
            // The height of the field follows in the next frame.
            let entity = cx.entity();
            cx.defer(move |cx| {
                entity.update(cx, |this, cx| {
                    this.show_caret();
                    cx.notify();
                })
            });
        }
        self.painted = Some(bounds);
        let view = self.composer.view();
        let seen = window.content_mask().bounds;
        if view.text.is_empty() {
            self.paint_placeholder(bounds.origin, shape, window, cx);
        }
        let selected = bytes(&self.composer, &view.selected);
        for rect in self.lines.rects(&selected, px(LINE_END)) {
            let rect = rect + bounds.origin;
            if rect.intersects(&seen) {
                window.paint_quad(fill(rect, Rgba::from(tint::SELECTION)));
            }
        }
        for (top, line) in self
            .lines
            .between(seen.top() - bounds.top(), seen.bottom() - bounds.top())
        {
            let origin = bounds.origin + point(px(0.), top);
            let _ = line.paint(origin, shape.line_height, TextAlign::Left, None, window, cx);
        }
        if self.focus.is_focused(window) && selected.is_empty() {
            let caret = self.lines.caret(selected.start) + bounds.origin;
            let caret = Bounds::new(caret.origin, size(px(2.), caret.size.height));
            window.paint_quad(fill(caret, rgb(color::ACCENT)));
        }
    }

    fn paint_placeholder(
        &self,
        origin: Point<Pixels>,
        shape: Shape,
        window: &mut Window,
        cx: &mut App,
    ) {
        let Some(font) = &self.font else { return };
        let mut run = runs(PLACEHOLDER.len(), &[], font);
        for run in &mut run {
            run.color = rgb(color::MUTED).into();
        }
        let line = window
            .text_system()
            .shape_line(PLACEHOLDER.into(), shape.font_size, &run, None);
        let _ = line.paint(origin, shape.line_height, TextAlign::Left, None, window, cx);
    }

    /// The text as painted last: its place in the window. Tests only.
    #[cfg(test)]
    pub(crate) fn painted(&self) -> Option<Bounds<Pixels>> {
        self.painted
    }

    #[cfg(test)]
    pub(crate) fn scrolled(&self) -> Pixels {
        self.scroll.offset().y
    }
}

/// Text runs of a line of `len` bytes, underlined in `underlined`.
fn runs(len: usize, underlined: &[Range<usize>], font: &Font) -> Vec<TextRun> {
    let mut cuts: Vec<usize> = underlined
        .iter()
        .flat_map(|range| [range.start, range.end])
        .chain([0, len])
        .collect();
    cuts.sort_unstable();
    cuts.dedup();
    cuts.windows(2)
        .map(|pair| TextRun {
            len: pair[1] - pair[0],
            font: font.clone(),
            color: rgb(color::TEXT).into(),
            background_color: None,
            underline: underlined
                .iter()
                .any(|range| range.start <= pair[0] && pair[1] <= range.end)
                .then(|| UnderlineStyle {
                    thickness: px(1.),
                    color: Some(rgb(color::ACCENT).into()),
                    wavy: false,
                }),
            strikethrough: None,
        })
        .collect()
}

impl Render for ComposeField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.settle(window);
        let entity = cx.entity();
        let line = px(LINE_HEIGHT);
        div()
            .id("compose-field")
            .debug_selector(|| "compose-field".into())
            .track_focus(&self.focus)
            .w_full()
            .p(px(PADDING))
            .rounded(radius::of(radius::CONTROL))
            .border_1()
            .border_color(rgb(color::SEPARATOR))
            .bg(rgb(color::BACKGROUND))
            .on_key_down(cx.listener(Self::key))
            .child(
                div()
                    .id("compose-text")
                    .debug_selector(|| "compose-text".into())
                    .h(line * self.rows())
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .text_size(drawn(text::NAME))
                    .on_mouse_down(MouseButton::Left, cx.listener(Self::press))
                    .on_mouse_move(cx.listener(Self::drag))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, window, cx| {
                                entity.update(cx, |this, cx| this.paint(bounds, window, cx));
                                let focus = entity.read(cx).focus.clone();
                                window.handle_input(
                                    &focus,
                                    ElementInputHandler::new(bounds, entity),
                                    cx,
                                );
                            },
                        )
                        .w_full()
                        .h(self.lines.height().max(line * self.rows())),
                    ),
            )
    }
}

impl EntityInputHandler for ComposeField {
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.focus.is_focused(window)
    }

    /// The only field of yebisu where iPadOS helps with spelling: a message
    /// is prose, and the terminal is not.
    fn text_input_configuration(
        &mut self,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> TextInputConfiguration {
        TextInputConfiguration {
            autocorrect: true,
            autocapitalize: Autocapitalize::Sentences,
            suggestions: true,
            input_action: TextInputAction::Enter,
        }
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let (range, text) = self.composer.editor().text_in(&range);
        *actual = Some(range);
        Some(text.to_owned())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let view = self.composer.view();
        Some(UTF16Selection {
            range: view.selected,
            reversed: view.reversed,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let msg = Msg::Select {
            range,
            reversed: false,
        };
        self.update(msg, window, cx);
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.composer.editor().len_utf16())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composer.view().marked
    }

    fn unmark_text(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.update(Msg::Unmark, window, cx);
    }

    fn paste(&mut self, _: ClipboardItem, _: &mut Window, cx: &mut Context<Self>) {
        cx.emit(FieldEvent::Paste);
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(range, text, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let text = text.to_owned();
        self.update(
            Msg::Mark {
                range,
                text,
                selected,
            },
            window,
            cx,
        );
    }

    /// The first row of the range, as UIKit's `firstRectForRange:` wants it.
    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let origin = self.painted?.origin;
        let range = bytes(&self.composer, &range);
        let first = self.lines.rects(&range, px(0.)).first().copied();
        Some(first.unwrap_or_else(|| self.lines.caret(range.start)) + origin)
    }

    fn selection_bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Vec<Bounds<Pixels>> {
        let Some(painted) = self.painted else {
            return Vec::new();
        };
        let range = bytes(&self.composer, &range);
        let rects = self.lines.rects(&range, px(LINE_END));
        rects
            .into_iter()
            .map(|rect| rect + painted.origin)
            .collect()
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        self.offset_at(at)
    }
}
