//! A dedicated palette input entity: its callbacks cannot enqueue terminal input
//! while it is the palette field. Once retired it stays GPUI's platform input
//! handler until the next draw; only then, behind the terminal's own guards,
//! does it hand callbacks to the terminal input path.
use crate::{app::Smoke, input::Input, terminal_painter::TerminalPainter};
use gpui::{prelude::*, *};
use sheprd_client::scrollback::MAX_SEARCH_QUERY_BYTES;
use std::ops::Range;
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

pub(crate) enum Event {
    Changed,
    Close(String),
    OwnEscape,
    Navigate(bool),
    Activate,
}
pub(crate) struct Field {
    pub focus: FocusHandle,
    pub input: Input,
    pub(super) retired: bool,
    pub(super) bounds: Option<Bounds<Pixels>>,
    pub(super) painter: TerminalPainter,
    pub(super) oversized: bool,
    pub(super) successor: Option<(WeakEntity<Smoke>, u64)>,
    pub(crate) live: Arc<AtomicBool>,
    pub(crate) native_ready: Arc<AtomicBool>,
    #[cfg(any(
        all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
        test
    ))]
    pub(super) qa: Option<super::qa::PaintRef>,
}
impl EventEmitter<Event> for Field {}
impl Field {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let mut painter = TerminalPainter::default();
        painter.set_appearance(14., 20., crate::theme::Theme::default());
        Self {
            focus: cx.focus_handle(),
            input: Input::default(),
            retired: false,
            bounds: None,
            painter,
            oversized: false,
            successor: None,
            live: Arc::new(AtomicBool::new(true)),
            native_ready: Arc::new(AtomicBool::new(true)),
            #[cfg(any(
                all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
                test
            ))]
            qa: None,
        }
    }
    /// `frame` is the owner's render count when the palette closed.
    pub fn retire(&mut self, successor: WeakEntity<Smoke>, frame: u64) {
        self.retired = true;
        self.live.store(false, Ordering::Release);
        check_tap!(@dropped(yebisu_check::event::Field::Palette, &self.input, "closed"));
        self.input = Input::default();
        self.successor = Some((successor, frame));
    }
    /// Runs `f` on the terminal input path for a retired field's native
    /// callback, or returns None and the field keeps its inert retired reply.
    ///
    /// GPUI swaps the platform input handler only in `Window::draw` (gpui-pre
    /// 0.3.12 window.rs:3685-3727), so the live UIKit client created at close
    /// still calls this field until the first post-close frame. The SDK never
    /// routes a retired client here (herdr-uikit 99d7928
    /// src/window/input_target.rs:75-80, 217). `Smoke` is never leased on
    /// this path: GPUI's platform handler enters through
    /// `AsyncWindowContext::update`, which refuses a borrowed app, and the
    /// owner drops its last handle to this field when it retires it.
    pub(super) fn forward<R>(
        &self,
        window: &mut Window,
        cx: &mut App,
        f: impl FnOnce(&mut Smoke, &mut Window, &mut Context<Smoke>) -> R,
    ) -> Option<R> {
        let (successor, frame) = self.successor.as_ref()?;
        let smoke = successor.upgrade()?;
        smoke.update(cx, |smoke, cx| {
            smoke
                .inherits_retired_palette(*frame, window)
                .then(|| f(smoke, window, cx))
        })
    }
    pub(super) fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(any(
            all(target_os = "ios", any(target_abi = "sim", feature = "device-check")),
            test
        ))]
        if let Some(qa) = &self.qa {
            let mut paint = qa.borrow_mut();
            paint.query.clone_from(&self.input.text);
            paint.marked_len = self
                .input
                .marked
                .as_ref()
                .map_or(0, |range| range.end.saturating_sub(range.start));
        }
        window.notify_text_input_changed(&self.focus);
        cx.emit(Event::Changed);
        cx.notify();
    }
    /// Reject large native insertions before constructing a new String.
    pub(super) fn replace(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        marked: bool,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.retired
            || !self.live.load(Ordering::Acquire)
            || !self.native_ready.load(Ordering::Acquire)
            || !self.focus.is_focused(window)
        {
            return;
        }
        // The search field is single-line. A platform Return callback or pasted
        // newline must not reach GPUI's single-line text shaper.
        if text.contains(['\r', '\n']) {
            return;
        }
        let mut chosen = range.clone().or(self.input.marked.clone());
        let chosen = chosen
            .get_or_insert_with(|| self.input.selected.clone())
            .clone();
        let removed = self
            .input
            .byte(chosen.end.max(chosen.start))
            .saturating_sub(self.input.byte(chosen.start));
        if self
            .input
            .text
            .len()
            .saturating_sub(removed)
            .saturating_add(text.len())
            > MAX_SEARCH_QUERY_BYTES
        {
            self.oversized = true;
            self.changed(window, cx);
            return;
        }
        self.oversized = false;
        // UIKit uses ordinary replacement for selection deletion inside marked
        // text. Keep the surrounding uncommitted clause, including its offset.
        let retained_mark = self.input.marked.clone().filter(|span| {
            !marked
                && range.as_ref().is_some_and(|range| {
                    range.start <= range.end
                        && span.start <= range.start
                        && range.end <= span.end
                        && range != span
                })
        });
        let removed_utf16 = self.input.text
            [self.input.byte(chosen.start)..self.input.byte(chosen.end.max(chosen.start))]
            .encode_utf16()
            .count();
        self.input.replace(range, text, marked, selected);
        if let Some(span) = retained_mark {
            let end = span
                .end
                .saturating_sub(removed_utf16)
                .saturating_add(text.encode_utf16().count());
            self.input.marked = (span.start < end).then_some(span.start..end);
        }
        self.changed(window, cx);
    }
    pub fn query(&self) -> Option<&str> {
        (!self.oversized).then_some(self.input.text.as_str())
    }
    fn copy(&self, cx: &mut Context<Self>) {
        let start = self.input.byte(self.input.selected.start);
        let end = self.input.byte(self.input.selected.end);
        if start < end {
            check_tap!(@copying(
                yebisu_check::event::Field::Palette,
                &self.input.text[start..end]
            ));
            cx.write_to_clipboard(ClipboardItem::new_string(
                self.input.text[start..end].to_owned(),
            ));
        }
    }
    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let read = cx.read_from_clipboard().and_then(|item| item.text());
        check_tap!(@pasted_text("palette", read.as_deref()));
        if let Some(text) = read {
            check_tap!(@typing(yebisu_check::event::Field::Palette, &text, &self.input));
            self.replace(None, &text, false, None, window, cx);
            check_tap!(@typed(&self.input));
        }
    }
    pub(crate) fn cut(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.retired
            || !self.live.load(Ordering::Acquire)
            || !self.native_ready.load(Ordering::Acquire)
            || !self.focus.is_focused(window)
        {
            return;
        }
        self.copy(cx);
        // Cut deletes exactly what Copy selected. An IME commit uses None to
        // replace the entire marked clause instead.
        self.replace(
            Some(self.input.selected.clone()),
            "",
            false,
            None,
            window,
            cx,
        );
    }
    pub(crate) fn key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.retired
            || !self.live.load(Ordering::Acquire)
            || !self.native_ready.load(Ordering::Acquire)
        {
            cx.stop_propagation();
            return;
        }
        #[cfg(target_os = "ios")]
        if let Some(action) = herdr_uikit::native_edit_action() {
            match action {
                herdr_uikit::NativeEditAction::Copy => self.copy(cx),
                herdr_uikit::NativeEditAction::Cut => self.cut(window, cx),
                herdr_uikit::NativeEditAction::Paste => self.paste(window, cx),
                herdr_uikit::NativeEditAction::SelectAll => {
                    self.input.selected = 0..self.input.text.encode_utf16().count();
                    self.changed(window, cx);
                }
            }
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        let key = event.keystroke.key.as_str();
        let app_toggle = ["cmd-shift-p", "cmd-/"].iter().any(|key| {
            Keystroke::parse(key).is_ok_and(|binding| {
                binding.key == event.keystroke.key && binding.modifiers == event.keystroke.modifiers
            })
        });
        if app_toggle && self.input.marked.is_none() {
            if !event.is_held {
                cx.emit(Event::Close(key.to_owned()));
            }
        } else if key == "escape" {
            if !event.is_held {
                cx.emit(Event::OwnEscape);
                if let Some(marked) = self.input.marked.clone() {
                    check_tap!(@dropped(
                        yebisu_check::event::Field::Palette,
                        &self.input,
                        "escape"
                    ));
                    self.input.replace(Some(marked), "", false, None);
                    self.changed(window, cx);
                } else {
                    cx.emit(Event::Close(key.to_owned()));
                }
            }
        } else if matches!(key, "up" | "down") && self.input.marked.is_none() {
            if !event.is_held {
                cx.emit(Event::Navigate(key == "up"));
            }
        } else if key == "enter" && self.input.marked.is_none() {
            if !event.is_held {
                cx.emit(Event::Activate);
            }
        } else if event.keystroke.modifiers.platform && matches!(key, "a" | "c" | "x" | "v") {
            match key {
                "a" => {
                    self.input.selected = 0..self.input.text.encode_utf16().count();
                    self.changed(window, cx);
                }
                "c" => self.copy(cx),
                "x" => self.cut(window, cx),
                "v" => self.paste(window, cx),
                _ => {}
            }
        } else if key == "backspace" && self.input.marked.is_none() {
            let mut range = self.input.selected.clone();
            if range.is_empty() {
                let byte = self.input.byte(range.start);
                if let Some(ch) = self.input.text[..byte].chars().next_back() {
                    range.start = range.start.saturating_sub(ch.len_utf16());
                }
            }
            self.replace(Some(range), "", false, None, window, cx);
        } else {
            // Printable/IME events must retain native default insertion.
            // The parent is fenced by the active bar, not propagation alone.
            return;
        }
        cx.stop_propagation();
        window.prevent_default();
    }
    pub(super) fn cursor(&self) -> Option<Bounds<Pixels>> {
        let bounds = self.bounds?;
        Some(Bounds::new(bounds.origin, size(px(1.), px(20.))))
    }
}
