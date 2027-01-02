//! The deck's text field: several lines, Japanese input, and candidates
//! where the text is drawn.
use super::{AnswerField, FieldEvent, LINE_HEIGHT, MAX_BYTES};
use gpui::{
    AppContext as _, Bounds, Context, Entity, EntityInputHandler as _, IntoElement, Pixels,
    Subscription, TestAppContext, VisualTestContext, Window, div, point, prelude::*, px,
};
use std::ops::Range;

/// A window that shows the field `width` wide.
struct Host {
    field: Entity<AnswerField>,
    width: f32,
    submitted: usize,
    _events: Subscription,
}

impl Render for Host {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .p(px(50.))
            .child(div().w(px(self.width)).child(self.field.clone()))
    }
}

fn field(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Host>, Entity<AnswerField>, &mut VisualTestContext) {
    let (host, cx) = cx.add_window_view(|_, cx| {
        let field = cx.new(AnswerField::new);
        let events = cx.subscribe(&field, |host: &mut Host, _, event, _| {
            host.submitted += usize::from(*event == FieldEvent::Submit);
        });
        Host {
            field,
            width,
            submitted: 0,
            _events: events,
        }
    });
    let field = host.read_with(cx, |host, _| host.field.clone());
    cx.update(|window, cx| {
        let focus = field.read(cx).focus_handle();
        focus.focus(window, cx);
    });
    cx.run_until_parked();
    (host, field, cx)
}

fn edit(
    field: &Entity<AnswerField>,
    cx: &mut VisualTestContext,
    change: impl FnOnce(&mut AnswerField, &mut Window, &mut Context<AnswerField>),
) {
    cx.update(|window, cx| field.update(cx, |field, cx| change(field, window, cx)));
    cx.run_until_parked();
}

fn bounds(
    field: &Entity<AnswerField>,
    cx: &mut VisualTestContext,
    range: Range<usize>,
) -> Bounds<Pixels> {
    cx.update(|window, cx| {
        field.update(cx, |field, cx| {
            field.bounds_for_range(range, Bounds::default(), window, cx)
        })
    })
    .unwrap_or_else(|| panic!("no bounds"))
}

#[gpui::test]
fn candidates_open_where_the_marked_text_is_drawn(cx: &mut TestAppContext) {
    let (_, field, cx) = field(cx, 240.);
    // Enough committed text to wrap, then a composition on a later row.
    let committed = "あ".repeat(40);
    edit(&field, cx, |field, window, cx| {
        field.replace_text_in_range(None, &committed, window, cx);
        field.replace_and_mark_text_in_range(None, "かんじ", None, window, cx);
    });
    let marked = field.read_with(cx, |field, _| field.input.marked.clone());
    assert_eq!(marked, Some(40..43));
    let at = bounds(&field, cx, 40..43);
    field.read_with(cx, |field, _| {
        let painted = field.current().unwrap_or_else(|| panic!("painted"));
        let start = field.input.byte(40);
        let row = painted.row_of(start);
        assert!(row > 0, "the text wraps");
        let drawn = painted.rows[row].clone();
        // The same shaped line and origin the glyphs were painted from.
        assert_eq!(at.origin.x, painted.origin.x + painted.x(&drawn, start));
        assert_eq!(at.origin.y, painted.origin.y + px(row as f32 * LINE_HEIGHT));
        assert_eq!(painted.byte_at(at.origin + point(px(0.5), px(1.))), start);
    });
}

#[gpui::test]
fn text_that_starts_a_wrapped_row_is_there_not_at_the_end_above(cx: &mut TestAppContext) {
    let (_, field, cx) = field(cx, 240.);
    edit(&field, cx, |field, window, cx| {
        field.replace_text_in_range(None, &"あ".repeat(60), window, cx);
    });
    let (start, origin) = field.read_with(cx, |field, _| {
        let painted = field.current().unwrap_or_else(|| panic!("painted"));
        let start = painted.rows[1].bytes.start;
        (field.utf16(start), painted.origin)
    });
    let at = bounds(&field, cx, start..start + 1);
    assert_eq!(at.origin, origin + point(px(0.), px(LINE_HEIGHT)));
    let caret = bounds(&field, cx, start..start);
    assert_eq!(caret.origin.y, origin.y, "a caret stays at the row's end");
}

#[gpui::test]
fn return_breaks_the_line_command_return_sends_and_the_field_grows(cx: &mut TestAppContext) {
    let (host, field, cx) = field(cx, 400.);
    cx.simulate_input("one");
    let height = |cx: &mut VisualTestContext| {
        cx.debug_bounds("answer-deck-field")
            .map(|bounds| f32::from(bounds.size.height))
            .unwrap_or_default()
    };
    let before = height(cx);
    cx.simulate_keystrokes("enter");
    cx.simulate_input("two");
    cx.run_until_parked();
    assert_eq!(field.read_with(cx, |f, _| f.text().to_owned()), "one\ntwo");
    assert!(height(cx) > before);
    assert_eq!(host.read_with(cx, |host, _| host.submitted), 0);
    cx.simulate_keystrokes("cmd-enter");
    assert_eq!(host.read_with(cx, |host, _| host.submitted), 1);
    // A line break that arrives as text, from dictation or the software
    // keyboard, never sends. While composing it is the composition's end.
    edit(&field, cx, |field, window, cx| {
        field.replace_and_mark_text_in_range(None, "に", None, window, cx);
        field.replace_text_in_range(None, "\n", window, cx);
    });
    assert_eq!(host.read_with(cx, |host, _| host.submitted), 1);
    edit(&field, cx, |field, window, cx| {
        field.unmark_text(window, cx);
        for text in ["\n", "\r", "\r\n", "no, first\rthis"] {
            field.replace_text_in_range(None, text, window, cx);
        }
    });
    assert_eq!(host.read_with(cx, |host, _| host.submitted), 1);
    assert_eq!(
        field.read_with(cx, |f, _| f.text().to_owned()),
        "one\ntwoに\n\n\nno, first\nthis"
    );
}

#[gpui::test]
fn the_caret_moves_and_deletes_whole_characters(cx: &mut TestAppContext) {
    let (_, field, cx) = field(cx, 400.);
    edit(&field, cx, |field, window, cx| {
        field.replace_text_in_range(None, "a🦀b\ncd", window, cx);
    });
    let text = |cx: &mut VisualTestContext| field.read_with(cx, |f, _| f.text().to_owned());
    cx.simulate_keystrokes("home right right backspace");
    cx.run_until_parked();
    assert_eq!(text(cx), "ab\ncd");
    // Down to the same place across, and up again.
    cx.simulate_keystrokes("right down");
    cx.simulate_input("x");
    cx.run_until_parked();
    cx.simulate_keystrokes("left up backspace");
    cx.run_until_parked();
    assert_eq!(text(cx), "a\ncdx");
    cx.simulate_keystrokes("cmd-a backspace");
    assert_eq!(text(cx), "");
    // Control characters and too much text are refused.
    edit(&field, cx, |field, window, cx| {
        field.replace_text_in_range(None, "\u{1b}[2J", window, cx);
        field.replace_text_in_range(None, &"x".repeat(MAX_BYTES + 1), window, cx);
    });
    assert_eq!(text(cx), "");
}

/// The empty field draws what it is for. That is no text, wherever it is
/// pressed or asked about, and however it wraps.
#[gpui::test]
fn the_words_of_an_empty_field_have_no_places(cx: &mut TestAppContext) {
    for width in [400., 60.] {
        let (_, field, cx) = field(cx, width);
        let says = "Your own words, 自分の言葉で";
        edit(&field, cx, |field, _, cx| {
            field.set_placeholder(says.into(), cx)
        });
        let bounds = cx.debug_bounds("answer-deck-field");
        let bounds = bounds.unwrap_or_else(|| panic!("not drawn"));
        let corners = [bounds.origin, bounds.center(), bounds.bottom_right()];
        for at in corners {
            edit(&field, cx, |field, window, cx| {
                assert_eq!(field.character_index_for_point(at, window, cx), Some(0));
            });
        }
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.simulate_keystrokes("down up left right");
        cx.run_until_parked();
        edit(&field, cx, |field, window, cx| {
            let caret = field.selected_text_range(false, window, cx);
            assert_eq!(caret.map(|caret| caret.range), Some(0..0));
            field.replace_text_in_range(None, "lint", window, cx);
            assert_eq!(field.text(), "lint");
        });
    }
}
