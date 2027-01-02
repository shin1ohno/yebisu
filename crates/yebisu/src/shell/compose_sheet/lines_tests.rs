//! The layout that the caret, taps and the IME share.
use super::lines::{Lines, Shape};
use gpui::{SharedString, TestAppContext, TextRun, UnderlineStyle, WindowTextSystem, point, px};
use std::{cell::Cell, ops::Range, rc::Rc};

const SHAPE: Shape = Shape {
    width: px(100.),
    font_size: px(16.),
    line_height: px(22.),
};

struct Page {
    lines: Lines,
    text: String,
    /// How many lines the last `show` shaped.
    shaped: usize,
    system: Rc<WindowTextSystem>,
}

impl Page {
    fn new(cx: &mut TestAppContext, text: &str) -> Self {
        let cx = cx.add_empty_window();
        let system = cx.update(|window, _| window.text_system().clone());
        let mut page = Self {
            lines: Lines::default(),
            text: String::new(),
            shaped: 0,
            system,
        };
        page.show(text, &[]);
        page
    }

    fn show(&mut self, text: &str, underlined: &[Range<usize>]) {
        let shaped = Cell::new(0);
        self.lines.update(text, underlined, SHAPE, |line, _| {
            shaped.set(shaped.get() + 1);
            draw(&self.system, line)
        });
        self.shaped = shaped.get();
        self.text = text.to_owned();
    }

    fn rows(&self) -> f32 {
        f32::from(self.lines.height()) / 22.
    }
}

fn draw(system: &WindowTextSystem, line: SharedString) -> gpui::WrappedLine {
    let run = TextRun {
        len: line.len(),
        font: gpui::font(".SystemUIFont"),
        color: gpui::black(),
        background_color: None,
        underline: None::<UnderlineStyle>,
        strikethrough: None,
    };
    system
        .shape_text(line, px(16.), &[run], Some(px(100.)), None)
        .map(|mut lines| lines.pop().unwrap_or_default())
        .unwrap_or_else(|error| panic!("{error}"))
}

const JAPANESE: &str = "この長い文は必ず何行かに折り返されて表示されます\n次の行";

#[gpui::test]
fn every_character_is_found_again_from_its_own_caret(cx: &mut TestAppContext) {
    for text in [
        "",
        "ls",
        "one\n\nthree\n",
        JAPANESE,
        "wrap these english words now\nand",
    ] {
        let page = Page::new(cx, text);
        for (byte, _) in text.char_indices().chain([(text.len(), ' ')]) {
            let caret = page.lines.caret(byte);
            assert!(
                caret.bottom() <= page.lines.height().max(px(22.)),
                "{text:?} {byte}"
            );
            let inside = caret.origin + point(px(0.1), px(11.));
            assert_eq!(page.lines.nearest(inside), byte, "{text:?} at {byte}");
        }
    }
}

#[gpui::test]
fn a_range_over_wrapped_rows_has_one_rectangle_for_each_row(cx: &mut TestAppContext) {
    let page = Page::new(cx, JAPANESE);
    let first = JAPANESE.find('\n').unwrap_or_default();
    assert!(page.rows() >= 4., "the first line wraps: {}", page.rows());
    let rects = page.lines.rects(&(0..first), px(0.));
    assert_eq!(rects.len() as f32, page.rows() - 1.);
    // The same edges as the carets at both ends of each rectangle.
    assert_eq!(rects[0].origin, page.lines.caret(0).origin);
    for pair in rects.windows(2) {
        assert_eq!(pair[1].top(), pair[0].top() + px(22.));
        assert_eq!(pair[1].left(), px(0.));
    }
    // One character in the second row is one rectangle at its caret.
    let second = page.lines.nearest(point(px(0.), px(33.)));
    let next = second + JAPANESE[second..].chars().next().map_or(0, char::len_utf8);
    let one = page.lines.rects(&(second..next), px(0.));
    assert_eq!(one.len(), 1);
    assert_eq!(one[0].origin, page.lines.caret(second).origin);
    // An empty line inside a selection shows its line end.
    let page = Page::new(cx, "a\n\nb");
    assert_eq!(page.lines.rects(&(0..4), px(6.)).len(), 3);
    assert_eq!(page.lines.rects(&(0..4), px(0.)).len(), 2);
}

#[gpui::test]
fn a_point_outside_the_text_is_its_nearest_end(cx: &mut TestAppContext) {
    let page = Page::new(cx, "ab\ncd");
    for (x, y, byte) in [
        (-9., -9., 0),
        (50., -1., 0),
        (-5., 30., 3),
        (90., 30., 5),
        (0., 900., 5),
    ] {
        assert_eq!(page.lines.nearest(point(px(x), px(y))), byte, "{x} {y}");
    }
}

#[gpui::test]
fn an_edit_shapes_only_the_line_it_changes(cx: &mut TestAppContext) {
    let text: String = (0..2_000).map(|n| format!("line {n}\n")).collect();
    let mut page = Page::new(cx, &text);
    let at = text.find("line 1000").unwrap_or_default();
    let mut edited = text.clone();
    edited.insert(at, 'x');
    page.show(&edited, &[]);
    assert_eq!(page.shaped, 1);
    page.show(&text, &[]);
    assert_eq!(page.shaped, 1);
    page.show(&text, std::slice::from_ref(&(at..at + 4)));
    assert_eq!(page.shaped, 1, "the underline of an IME");
    page.show(&text.replacen("line 1000\n", "", 1), &[]);
    assert_eq!(page.shaped, 0, "a line that goes");
    let last = page.text.len();
    assert_eq!(page.lines.nearest(point(px(0.), px(1e9))), last);
}
