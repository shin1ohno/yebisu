//! Input methods. The composition stays on the iPad and is painted at the caret
//! of the picture on the screen; the host hears only that one is open, and gets
//! the finished text. Candidate windows are placed by `bounds_for_range`, which
//! answers from what the last frame painted, so both use the same coordinates.
use super::{RemoteSurface, paint, sent};
use crate::{input::Input, shell::style::color};
use gpui::{
    Bounds, Context, EntityInputHandler, Pixels, Point, ShapedLine, TextAlign, TextRun,
    UTF16Selection, UnderlineStyle, Window, fill, point, px, rgb, size,
};
use std::ops::Range;
use yebisu_scene_client::KeyWindow;
use yebisu_scene_wire::ClientControl;

/// The text size of a composition, from the height of the caret.
const PART_OF_CARET: f32 = 0.78;
const TEXT_SIZES: Range<f32> = 11.0..32.0;
/// The caret where the host names none: at the foot of the window, a line high.
const FALLBACK: f32 = 20.0;

/// What the last frame painted.
#[derive(Clone)]
struct Painted {
    caret: Bounds<Pixels>,
    /// The composition's line and its top left corner.
    line: Option<(ShapedLine, Point<Pixels>)>,
}

#[derive(Default)]
pub(super) struct Composition {
    pub(super) input: Input,
    /// The window that knows of the composition.
    told: Option<KeyWindow>,
    painted: Option<Painted>,
}

impl Composition {
    pub(super) fn is_open(&self) -> bool {
        self.input.marked.is_some()
    }

    /// The caret as painted.
    pub(super) fn caret(&self) -> Option<Bounds<Pixels>> {
        self.painted.as_ref().map(|painted| painted.caret)
    }

    fn clear(&mut self) {
        self.input = Input::default();
        self.told = None;
        if let Some(painted) = &mut self.painted {
            painted.line = None;
        }
    }

    /// A composition belongs to the window it was started in. True when it
    /// ended because that is no longer in front.
    pub(super) fn follow(&mut self, front: Option<KeyWindow>) -> bool {
        let id = |window: KeyWindow| (window.connection, window.win);
        let same = self.told.map(id) == front.map(id);
        if !self.is_open() || same {
            return false;
        }
        // The other window, or the other connection, heard nothing of it.
        self.clear();
        true
    }
}

impl RemoteSurface {
    /// The place for typed text in the picture on the screen.
    fn caret_place(&self) -> Option<Bounds<Pixels>> {
        let front = self.screen.front()?;
        let place = self.place_of(front.window())?;
        if let Some(caret) = front.notes().caret {
            return Some(paint::bounds_of(place.to_window(caret)));
        }
        let picture = paint::bounds_of(place.bounds);
        let line = px(FALLBACK);
        Some(Bounds::new(
            point(picture.left() + line, picture.bottom() - line * 2.0),
            size(px(0.0), line),
        ))
    }

    /// Paints the composition at the caret. True when the caret has moved, so
    /// the system has to ask for it again.
    pub(super) fn paint_caret(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let before = self.ime.caret();
        let caret = self.caret_place().map(|mut caret| {
            caret.size.height = caret.size.height.max(px(TEXT_SIZES.start));
            caret
        });
        self.ime.painted = caret.map(|caret| Painted { caret, line: None });
        if let Some(caret) = caret
            && self.ime.is_open()
        {
            let line = self.paint_composition(caret, window, cx);
            if let Some(painted) = &mut self.ime.painted {
                painted.line = Some(line);
            }
        }
        caret.is_some() && before != caret
    }

    fn paint_composition(
        &self,
        caret: Bounds<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> (ShapedLine, Point<Pixels>) {
        let Input {
            text,
            marked,
            selected,
        } = &self.ime.input;
        let height = caret.size.height;
        let font_size = (height * PART_OF_CARET).clamp(px(TEXT_SIZES.start), px(TEXT_SIZES.end));
        let underline = marked.as_ref().map(|_| UnderlineStyle {
            thickness: px(1.0),
            color: Some(rgb(color::TEXT).into()),
            wavy: false,
        });
        let run = TextRun {
            len: text.len(),
            font: window.text_style().font(),
            color: rgb(color::TEXT).into(),
            background_color: None,
            underline,
            strikethrough: None,
        };
        let line = window
            .text_system()
            .shape_line(text.clone().into(), font_size, &[run], None);
        // It starts at the caret. What would leave the window moves back, so
        // that its end can be seen.
        let room = window.viewport_size().width;
        let left = caret.left().min(room - line.width - px(2.0)).max(px(0.0));
        let origin = point(left, caret.top());
        let bounds = Bounds::new(origin, size(line.width, height));
        window.paint_quad(fill(bounds, rgb(color::RAISED)));
        let x = |utf16: usize| line.x_for_index(self.ime.input.byte(utf16));
        let (from, to) = (x(selected.start), x(selected.end.max(selected.start)));
        let chosen = Bounds::new(
            origin + point(from, px(0.0)),
            size((to - from).max(px(2.0)), height),
        );
        window.paint_quad(fill(chosen, rgb(color::SLATE)));
        if let Err(error) = line.paint(origin, height, TextAlign::Left, None, window, cx) {
            tracing::warn!(%error, "composition not painted");
        }
        (line, origin)
    }

    /// The composition is over without a text.
    fn drop_composition(&mut self) {
        let told = self.ime.told;
        self.ime.clear();
        self.say(told.map(|window| ClientControl::Unmark { win: window.win }));
    }

    fn commit(&mut self, text: &str, cx: &mut Context<Self>) {
        let told = self.ime.told;
        self.ime.clear();
        if text.is_empty() {
            self.say(told.map(|window| ClientControl::Unmark { win: window.win }));
        } else if let Some(typed) = self.keys.typed(text) {
            // While a composition is open the host types nothing for a key.
            self.say(told.map(|window| ClientControl::Unmark { win: window.win }));
            self.say(typed);
        } else if let Some(front) = self.screen.front() {
            sent(front.uplink().commit(front.window(), text));
        }
        cx.notify();
    }
}

/// The document that UIKit sees is the composition alone. What the host's field
/// holds would need a round trip for every question.
impl EntityInputHandler for RemoteSurface {
    fn accepts_text_input(&self, window: &mut Window, _: &mut Context<Self>) -> bool {
        self.takes_text() && self.focus.is_focused(window)
    }

    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let input = &self.ime.input;
        let (start, end) = (input.byte(range.start), input.byte(range.end));
        let units = |bytes: usize| {
            let before = input.text.get(..bytes).unwrap_or_default();
            before.encode_utf16().count()
        };
        *actual = Some(units(start)..units(end.max(start)));
        input.text.get(start..end.max(start)).map(str::to_owned)
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.ime.input.selected.clone(),
            reversed: false,
        })
    }

    fn set_selected_text_range(
        &mut self,
        range: Range<usize>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let end = self.ime.input.text.encode_utf16().count();
        let start = range.start.min(end);
        self.ime.input.selected = start..range.end.clamp(start, end);
        cx.notify();
    }

    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.ime.input.text.encode_utf16().count())
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.ime.input.marked.clone()
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        if self.ime.is_open() {
            self.drop_composition();
            cx.notify();
        }
    }

    fn paste(&mut self, item: gpui::ClipboardItem, _: &mut Window, _: &mut Context<Self>) {
        if let (Some(text), Some(front)) = (item.text(), self.screen.front()) {
            sent(front.uplink().paste(front.window(), &text));
        }
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text_input(window, cx) {
            return;
        }
        // Whatever part of the composition it replaces, all of it is finished.
        self.ime.input.replace(range, text, false, None);
        let text = std::mem::take(&mut self.ime.input.text);
        self.commit(&text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.accepts_text_input(window, cx) {
            return;
        }
        self.ime.input.replace(range, text, true, selected);
        // Finished text has left the document, so all of it is composition.
        let end = self.ime.input.text.encode_utf16().count();
        self.ime.input.marked = (end > 0).then_some(0..end);
        if end == 0 {
            self.drop_composition();
        } else if self.ime.told.is_none() {
            let front = self.screen.front().map(|shown| shown.key_window());
            self.ime.told = front;
            self.say(front.map(|window| ClientControl::Marked { win: window.win }));
        }
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let Painted { caret, line } = self.ime.painted.as_ref()?;
        let Some((line, origin)) = line else {
            return Some(*caret);
        };
        let x = |utf16: usize| line.x_for_index(self.ime.input.byte(utf16));
        let (from, to) = (x(range.start), x(range.end.max(range.start)));
        Some(Bounds::new(
            *origin + point(from, px(0.0)),
            size(to - from, caret.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let (line, origin) = self.ime.painted.as_ref()?.line.as_ref()?;
        let index = line.closest_index_for_x(at.x - origin.x);
        let before = self.ime.input.text.get(..index)?;
        Some(before.encode_utf16().count())
    }
}
