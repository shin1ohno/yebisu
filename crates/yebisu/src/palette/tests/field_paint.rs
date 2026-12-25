//! Issue 741: the palette's and Find's fields show the selected range, where
//! the IME is told it is.
use crate::shell::style::{color, tint};
use gpui::{
    Background, Bounds, Context, EntityInputHandler, FocusHandle, Render, Rgba, ScaledPixels,
    TestAppContext, VisualTestContext, px, size,
};

/// The selection-coloured quads of the last frame, as far as they show.
fn tinted(cx: &mut VisualTestContext) -> Vec<Bounds<ScaledPixels>> {
    painted(cx, Rgba::from(tint::SELECTION))
}

/// Whether the caret is drawn: a quad of its colour taller than an underline.
fn caret(cx: &mut VisualTestContext) -> bool {
    painted(cx, gpui::rgb(color::TEXT))
        .iter()
        .any(|quad| quad.size.height > quad.size.width)
}

fn painted(cx: &mut VisualTestContext, colour: Rgba) -> Vec<Bounds<ScaledPixels>> {
    let colour: Background = colour.into();
    cx.update(|window, _| {
        window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == colour)
            .map(|quad| quad.bounds)
            .collect()
    })
}

fn shows_its_selection<F: Render + EntityInputHandler>(
    cx: &mut TestAppContext,
    selector: &'static str,
    new: fn(&mut Context<F>) -> F,
    focus: fn(&F) -> &FocusHandle,
) {
    let (field, cx) = cx.add_window_view(|_, cx| new(cx));
    cx.simulate_resize(size(px(400.), px(100.)));
    cx.update(|window, cx| {
        window.activate_window();
        field.update(cx, |field, cx| {
            focus(field).clone().focus(window, cx);
            field.replace_text_in_range(None, "split", window, cx);
        });
    });
    cx.run_until_parked();
    assert_eq!(tinted(cx), [], "{selector}: only a caret");
    assert!(caret(cx), "{selector}: no caret");
    cx.simulate_keystrokes("cmd-a");
    cx.run_until_parked();
    let whole = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} not drawn"));
    for range in [0..5, 1..3] {
        let expected = cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                if range != (0..5) {
                    field.set_selected_text_range(range.clone(), window, cx);
                    cx.notify();
                }
                let bounds = field.bounds_for_range(range.clone(), Bounds::default(), window, cx);
                bounds
                    .unwrap_or_else(|| panic!("{selector}: no bounds"))
                    .scale(window.scale_factor())
            })
        });
        cx.run_until_parked();
        let [shown] = tinted(cx)[..] else {
            panic!("{selector}: {range:?}: {:?}", tinted(cx));
        };
        // Quads lie on whole device pixels.
        for (shown, told) in [
            (shown.left(), expected.left()),
            (shown.right(), expected.right()),
        ] {
            let off = (shown.as_f32() - told.as_f32()).abs();
            assert!(off < 1., "{selector}: {range:?}: {shown:?}, {told:?}");
        }
    }
    let select = |cx: &mut VisualTestContext, text: Option<&str>, range: std::ops::Range<usize>| {
        cx.update(|window, cx| {
            field.update(cx, |field, cx| {
                if let Some(text) = text {
                    field.replace_text_in_range(None, text, window, cx);
                }
                field.set_selected_text_range(range, window, cx);
                cx.notify();
            });
        });
        cx.run_until_parked();
    };
    select(cx, None, 2..2);
    assert_eq!(tinted(cx), [], "{selector}: the caret alone again");
    assert!(caret(cx), "{selector}: no caret in the text");
    // Longer than the field, the text shows its end: a range before that is
    // out of sight, and the whole range covers the field and no more.
    let long = "k".repeat(200);
    select(cx, Some(&long), 0..3);
    assert_eq!(tinted(cx), [], "{selector}: tint over unselected text");
    select(cx, None, 0..205);
    let scale = cx.update(|window, _| window.scale_factor());
    let [shown] = tinted(cx)[..] else {
        panic!("{selector}: {:?}", tinted(cx));
    };
    let whole = whole.scale(scale);
    assert_eq!((shown.left(), shown.right()), (whole.left(), whole.right()));
}

#[gpui::test]
fn issue_741_the_palette_field_shows_the_selected_range(cx: &mut TestAppContext) {
    use crate::palette::field::Field;
    shows_its_selection(cx, "palette-field", Field::new, |field| &field.focus);
}

#[gpui::test]
fn issue_741_the_find_field_shows_the_selected_range(cx: &mut TestAppContext) {
    use crate::find::field::Field;
    shows_its_selection(cx, "terminal-search-field", Field::new, |field| {
        &field.focus
    });
}
