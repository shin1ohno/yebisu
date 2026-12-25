//! The Send feedback page's text field: several lines that wrap and grow
//! with the text. The drawn text's own layout answers where the caret, the
//! IME's candidates and a tap are, so they cannot differ from the drawing.
use crate::{
    app::Smoke,
    input::{Input, LineEdit},
    settings_pages::{Page, feedback::MAX_TEXT_BYTES},
    shell::style::{color, metric, radius, tint},
};
use gpui::{prelude::*, *};
use std::ops::Range;

pub(super) const LABEL: &str = "Your feedback";
const PLACEHOLDER: &str = "What happened, or what would you like?";
const MIN_HEIGHT: f32 = 112.;
/// Kept between the caret and the edge of the page when it scrolls there.
const REVEAL_MARGIN: f32 = metric::INSET;

/// What the caret was last scrolled into view for: the text's length, the
/// caret, and the height of the page's visible part.
type Revealed = (usize, usize, Pixels);

/// Characters that draw nothing or reorder what is drawn, so the preview would
/// not show what the issue holds. Joiners and variation selectors are part of
/// emoji and scripts, and stay.
fn unseen(ch: char) -> bool {
    ch.is_control()
        || matches!(
            ch,
            '\u{200b}'
                | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}'
                | '\u{feff}'
                | '\u{fff9}'..='\u{fffb}'
                | '\u{e0000}'..='\u{e007f}'
        )
}

pub(crate) struct FeedbackField {
    input: Input,
    owner: WeakEntity<Smoke>,
    focus: FocusHandle,
    /// The page's scroll, moved to keep the caret in sight.
    scroll: ScrollHandle,
    revealed: Option<Revealed>,
    /// The layout drawn last and the text it stands for.
    painted: Option<(TextLayout, String)>,
    /// The last edit would have made the text longer than the field holds.
    pub(super) full: bool,
}

impl FeedbackField {
    pub(super) fn new(
        owner: WeakEntity<Smoke>,
        scroll: ScrollHandle,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            input: Input::default(),
            owner,
            focus: cx.focus_handle(),
            scroll,
            revealed: None,
            painted: None,
            full: false,
        }
    }

    pub(super) fn text(&self) -> &str {
        &self.input.text
    }

    pub(super) fn focus_handle(&self) -> &FocusHandle {
        &self.focus
    }

    /// The page closes: a composition ends as typed, and the text stays.
    pub(super) fn leave(&mut self, cx: &mut Context<Self>) {
        self.input.marked = None;
        self.revealed = None;
        cx.notify();
    }

    /// The page is on screen; a late UIKit callback finds the field closed.
    fn live(&self, cx: &App) -> bool {
        self.owner.upgrade().is_some_and(|owner| {
            let owner = owner.read(cx);
            owner.settings_modal && owner.settings_page == Page::Feedback
        })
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
        // Line breaks as `\n`; what the preview could not show stays out.
        let text: String = text
            .replace("\r\n", "\n")
            .replace(['\r', '\u{2028}', '\u{2029}'], "\n")
            .chars()
            .filter(|ch| matches!(ch, '\n' | '\t') || !unseen(*ch))
            .collect();
        let chosen = range
            .as_ref()
            .or(self.input.marked.as_ref())
            .unwrap_or(&self.input.selected);
        let start = self.input.byte(chosen.start);
        let end = self.input.byte(chosen.end.max(chosen.start));
        self.full = self.input.text.len() - (end - start) + text.len() > MAX_TEXT_BYTES;
        if !self.full {
            self.input.replace(range, &text, marked, selected);
        }
        self.changed(window, cx);
    }

    fn changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        window.notify_text_input_changed(&self.focus);
        cx.notify();
    }

    /// UIKit gives a key to the IME first while it composes, so a key that
    /// arrives here with marked text is not this field's.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if !self.accepts_text_input(window, cx) || self.input.marked.is_some() {
            return;
        }
        if let Some(edit) = self.input.line_edit(&event.keystroke) {
            match edit {
                LineEdit::Caret(at) => self.input.selected = at..at,
                LineEdit::Delete(range) if range.is_empty() => {}
                LineEdit::Delete(range) => self.edit(Some(range), "", false, None, window, cx),
            }
            self.changed(window, cx);
            cx.stop_propagation();
            window.prevent_default();
            return;
        }
        let key = event.keystroke.key.as_str();
        let mut range = self.input.selected.clone();
        match (event.keystroke.modifiers.platform, key) {
            (true, "a") => self.input.selected = 0..self.input.text.encode_utf16().count(),
            (true, "c" | "x") => {
                if !range.is_empty() {
                    let text =
                        &self.input.text[self.input.byte(range.start)..self.input.byte(range.end)];
                    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
                    if key == "x" {
                        self.edit(Some(range), "", false, None, window, cx);
                    }
                }
            }
            (true, "v") => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.edit(None, &text, false, None, window, cx);
                }
            }
            (false, "enter") => self.edit(None, "\n", false, None, window, cx),
            (false, "escape") => window.dismiss_virtual_keyboard(),
            (false, "up" | "down") => {
                let to = self.row_away(range.end, key == "up");
                self.input.selected = to..to;
            }
            (false, "backspace" | "delete" | "left" | "right") => {
                if range.is_empty() {
                    let before = self.input.text[..self.input.byte(range.start)]
                        .chars()
                        .next_back()
                        .map_or(0, char::len_utf16);
                    let after = self.input.text[self.input.byte(range.end)..]
                        .chars()
                        .next()
                        .map_or(0, char::len_utf16);
                    if matches!(key, "left" | "backspace") {
                        range.start -= before;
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
            _ => return,
        }
        self.changed(window, cx);
        cx.stop_propagation();
        window.prevent_default();
    }

    /// The layout on screen, unless the text changed since.
    fn current(&self) -> Option<&TextLayout> {
        self.painted
            .as_ref()
            .filter(|(_, text)| *text == self.input.text)
            .map(|(layout, _)| layout)
    }

    /// The caret's place before the UTF-16 `index`, one row tall.
    fn caret(&self, index: usize) -> Option<Bounds<Pixels>> {
        let layout = self.current()?;
        // The placeholder's layout stands for an empty text.
        let at = layout.position_for_index(self.input.byte(index))?;
        Some(Bounds::new(at, size(px(1.), layout.line_height())))
    }

    /// The UTF-16 index drawn nearest to `point`.
    fn index_at(&self, point: Point<Pixels>) -> Option<usize> {
        let layout = self.current()?;
        let text = &self.input.text;
        if text.is_empty() {
            return Some(0);
        }
        let mut index = match layout.index_for_position(point) {
            Ok(index) => {
                // The character under the point: before or after it.
                let next = text[index..]
                    .chars()
                    .next()
                    .map_or(index, |ch| index + ch.len_utf8());
                let x = |index| layout.position_for_index(index).map(|at| at.x);
                match (x(index), x(next)) {
                    (Some(left), Some(right)) if right > left && point.x > (left + right) / 2. => {
                        next
                    }
                    _ => index,
                }
            }
            Err(index) => index.min(text.len()),
        };
        while !text.is_char_boundary(index) {
            index -= 1;
        }
        Some(text[..index].encode_utf16().count())
    }

    /// The caret's index one drawn row up or down; the start or the end of
    /// the text past the first or the last row.
    fn row_away(&self, index: usize, up: bool) -> usize {
        let end = self.input.text.encode_utf16().count();
        let edge = if up { 0 } else { end };
        let (Some(caret), Some(layout)) = (self.caret(index), self.current()) else {
            return edge;
        };
        let middle = caret.center().y;
        let y = if up {
            middle - caret.size.height
        } else {
            middle + caret.size.height
        };
        let text = layout.bounds();
        if y < text.top() || y > text.bottom() {
            return edge;
        }
        self.index_at(point(caret.left(), y)).unwrap_or(edge)
    }

    /// Paints the caret and, when it or the visible height changed, scrolls
    /// the page so that the caret can be seen above the keyboard.
    fn paint(&mut self, layout: TextLayout, window: &mut Window) {
        self.painted = Some((layout, self.input.text.clone()));
        if !self.focus.is_focused(window) {
            self.revealed = None;
            return;
        }
        let Some(caret) = self.caret(self.input.selected.end) else {
            return;
        };
        window.paint_quad(fill(caret, rgb(color::ACCENT)));
        let page = self.scroll.bounds();
        let now = (
            self.input.text.len(),
            self.input.selected.end,
            page.size.height,
        );
        if self.revealed.replace(now) == Some(now) {
            return;
        }
        let margin = px(REVEAL_MARGIN);
        let below = caret.bottom() + margin - page.bottom();
        let above = page.top() + margin - caret.top();
        let shift = if below > px(0.) {
            -below
        } else if above > px(0.) {
            above
        } else {
            return;
        };
        let offset = self.scroll.offset();
        let y = (offset.y + shift)
            .min(px(0.))
            .max(-self.scroll.max_offset().y);
        self.scroll.set_offset(point(offset.x, y));
        window.invalidate_character_coordinates();
        window.request_animation_frame();
    }

    /// The text with its selection and composition marked, or the
    /// placeholder.
    fn styled(&self) -> StyledText {
        if self.input.text.is_empty() {
            return StyledText::new(PLACEHOLDER);
        }
        let bytes = |range: &Range<usize>| self.input.byte(range.start)..self.input.byte(range.end);
        let selection = Some(bytes(&self.input.selected))
            .filter(|range| !range.is_empty())
            .map(|range| {
                let style = HighlightStyle {
                    background_color: Some(tint::SELECTION.into()),
                    ..Default::default()
                };
                (range, style)
            });
        let composing = self.input.marked.as_ref().map(|marked| {
            let style = HighlightStyle {
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    ..Default::default()
                }),
                ..Default::default()
            };
            (bytes(marked), style)
        });
        StyledText::new(self.input.text.clone())
            .with_highlights(combine_highlights(selection, composing))
    }
}

impl Render for FeedbackField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        let text = self.styled();
        let layout = text.layout().clone();
        let active = self.focus.is_focused(window);
        let empty = self.input.text.is_empty();
        div()
            .id("feedback-field")
            .debug_selector(|| "feedback-field".into())
            .aria_label(LABEL)
            .track_focus(&self.focus)
            .relative()
            .w_full()
            .min_h(px(MIN_HEIGHT))
            .p(px(metric::INSET))
            .rounded(radius::of(radius::CONTROL))
            .border_1()
            .border_color(rgb(if active { color::ACCENT } else { color::SLATE }))
            .bg(rgb(color::BACKGROUND))
            .text_color(rgb(if empty { color::MUTED } else { color::TEXT }))
            .on_key_down(cx.listener(Self::key))
            .on_click(cx.listener(|this, event: &ClickEvent, window, cx| {
                if !this.live(cx) {
                    return;
                }
                this.focus.focus(window, cx);
                if this.input.marked.is_none()
                    && let Some(index) = this.index_at(event.position())
                {
                    this.input.selected = index..index;
                    window.notify_text_selection_changed(&this.focus);
                }
                window.request_virtual_keyboard();
                cx.notify();
            }))
            .child(text)
            // After the text, so its layout is this frame's.
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        entity.update(cx, |this, _| this.paint(layout, window));
                        let focus = entity.read(cx).focus.clone();
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                    },
                )
                .absolute()
                .inset_0(),
            )
            .children(crate::qa_ax::mark(
                crate::qa_ax::ids::SETTINGS_FEEDBACK_FIELD,
                LABEL,
            ))
    }
}

impl EntityInputHandler for FeedbackField {
    fn accepts_text_input(&self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        self.focus.is_focused(window) && self.live(cx)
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
        self.live(cx).then(|| UTF16Selection {
            range: self.input.selected.clone(),
            reversed: false,
        })
    }

    fn text_length_utf16(&mut self, _: &mut Window, cx: &mut Context<Self>) -> Option<usize> {
        self.live(cx)
            .then(|| self.input.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, cx: &mut Context<Self>) -> Option<Range<usize>> {
        self.input.marked.clone().filter(|_| self.live(cx))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.input.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, false, None, window, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.edit(range, text, true, selected, window, cx);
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
        let start = self.caret(range.start)?;
        let end = self.caret(range.end.max(range.start))?;
        // A range that wraps is answered with its part of the first row.
        let right = if end.top() == start.top() {
            end.left()
        } else {
            self.current()?.bounds().right()
        };
        Some(Bounds::from_corners(
            start.origin,
            point(right.max(start.right()), start.bottom()),
        ))
    }

    fn character_index_for_point(
        &mut self,
        point: Point<Pixels>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<usize> {
        if self.live(cx) {
            self.index_at(point)
        } else {
            None
        }
    }

    /// UIKit's selection: the software keyboard's trackpad and the text
    /// gestures, with no hardware keyboard.
    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text_input(window, cx) {
            return;
        }
        let start = self.input.byte(range.start);
        let end = self.input.byte(range.end.max(range.start));
        self.input.selected = self.input.text[..start].encode_utf16().count()
            ..self.input.text[..end].encode_utf16().count();
        window.notify_text_selection_changed(&self.focus);
        cx.notify();
    }
}
