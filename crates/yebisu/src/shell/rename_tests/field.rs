//! The field over the name: what it opens with, where it lies, what it says
//! and how it closes.
use super::*;
use crate::{
    input_port::tests::support::{self, tap},
    shell::rename::{LENGTH_HINT, field::field_bounds, normalize::MAX_CHARS},
};
use gpui::{EntityInputHandler, Pixels, Point, px, size};

fn hint(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> Option<&'static str> {
    view.read_with(cx, |this, _| {
        this.shell.rename.session.as_ref().and_then(|s| s.says())
    })
}

/// The name is selected, so typing replaces it; a tap or an arrow edits it.
#[gpui::test]
fn typing_replaces_the_name(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    assert_eq!(typed(&view, cx).as_deref(), Some("repo"));
    insert(&view, cx, "x");
    assert_eq!(typed(&view, cx).as_deref(), Some("x"));
    cx.simulate_keystrokes("escape");
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    assert_eq!(typed(&view, cx).as_deref(), Some("repo"), "a new session");
    cx.simulate_keystrokes("right");
    insert(&view, cx, "s");
    assert_eq!(typed(&view, cx).as_deref(), Some("repos"));
}

/// What is typed before the first frame with the field is for the field: it
/// has the cursor from the start.
#[gpui::test]
fn typing_before_the_field_is_drawn_goes_into_it(cx: &mut gpui::TestAppContext) {
    let mut desk = support::terminal(cx);
    desk.cx.update(|window, cx| {
        desk.view.update(cx, |this, cx| {
            let target = this
                .rename_target(space("w1"))
                .unwrap_or_else(|| panic!("fixture: no rename target"));
            this.begin_rename(target, RenameAnchor::SpaceRow);
            this.replace_text_in_range(None, "s", window, cx);
            assert_eq!(
                this.shell.rename.session.as_ref().map(|s| s.phase),
                Some(Phase::Measuring),
                "fixture: not drawn yet"
            );
        });
    });
    desk.insert("hip");
    let view = desk.view.clone();
    assert_eq!(typed(&view, desk.cx).as_deref(), Some("ship"));
    assert_eq!(phase(&view, desk.cx), Some(Phase::Open));
    assert_eq!(desk.received(), [""; 0]);
}

/// The field lies over the name it covers, follows it when it moves, and
/// the candidate window goes where its text is drawn.
#[gpui::test]
fn the_field_lies_over_the_name_and_follows_it(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    for (object, anchor) in [
        (space("w1"), RenameAnchor::SpaceRow),
        (tab("w1:t1"), RenameAnchor::TabLabel),
        (pane("w1:p1"), RenameAnchor::PaneChip),
    ] {
        opened(&view, cx, object.clone(), anchor);
        let over = |view: &Entity<Smoke>, cx: &mut VisualTestContext| {
            let name = view
                .read_with(cx, |this, _| this.shell.rename.slots.last(anchor, &object))
                .unwrap_or_else(|| panic!("{anchor:?} is not drawn"));
            let field = cx
                .debug_bounds("rename-field")
                .unwrap_or_else(|| panic!("no field over {anchor:?}"));
            assert_eq!(field, field_bounds(name.frame), "{anchor:?}");
            field
        };
        let before = over(&view, cx);
        assert!(before.size.width >= px(120.));
        let caret = cx.update(|window, cx| {
            view.update(cx, |this, cx| {
                this.bounds_for_range(0..0, before, window, cx)
                    .map(|bounds| bounds.origin)
            })
        });
        // The text starts where the name did.
        assert_eq!(caret.map(|at| at.x), Some(before.left() + px(4.)));
        cx.simulate_resize(size(px(1000.), px(900.)));
        draw(&view, cx);
        over(&view, cx);
        cx.simulate_resize(size(px(1200.), px(1000.)));
        draw(&view, cx);
        cx.simulate_keystrokes("escape");
    }
}

/// A tap beside the field closes it and does nothing else; one in it places
/// the caret.
#[gpui::test]
fn a_tap_beside_the_field_closes_it_and_nothing_else(cx: &mut gpui::TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    insert(&view, cx, "never");
    methods(&view, &receipts, cx);
    let field = cx
        .debug_bounds("rename-field")
        .unwrap_or_else(|| panic!("no field"));
    let at: Point<Pixels> = field.origin + point(px(5.), px(8.));
    cx.simulate_click(at, Modifiers::none());
    insert(&view, cx, "N");
    assert_eq!(typed(&view, cx).as_deref(), Some("Nnever"));
    // On another space's row: it is not opened.
    tap(cx, "sidebar-space-name-A-w2");
    assert_eq!(phase(&view, cx), None);
    assert_eq!(methods(&view, &receipts, cx), [""; 0], "the tap did more");
}

/// A name longer than a name can be loses the end of what went in, and the
/// field says so until there is room again. The input source keeps its text
/// until its composition is over.
#[gpui::test]
fn a_long_name_is_cut_and_says_so(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    insert(&view, cx, &"名".repeat(MAX_CHARS - 1));
    assert_eq!(hint(&view, cx), None);
    cx.simulate_keystrokes("left");
    mark(&view, cx, "ship");
    let count = |cx: &mut VisualTestContext| typed(&view, cx).map(|text| text.chars().count());
    assert_eq!(count(cx), Some(MAX_CHARS + 3), "cut under the input source");
    insert(&view, cx, "ship");
    assert_eq!(
        typed(&view, cx),
        Some(format!("{}s名", "名".repeat(MAX_CHARS - 2)))
    );
    assert_eq!(hint(&view, cx), Some(LENGTH_HINT));
    cx.simulate_keystrokes("backspace");
    assert_eq!(count(cx), Some(MAX_CHARS - 1));
    assert_eq!(hint(&view, cx), None);
}

/// Settings over the field: the field keeps its text and has the cursor
/// again when Settings closes.
#[gpui::test]
fn settings_over_the_field_keep_its_text(cx: &mut gpui::TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx, space("w1"), RenameAnchor::SpaceRow);
    insert(&view, cx, "sh");
    cx.simulate_keystrokes("cmd-,");
    draw(&view, cx);
    assert!(cx.debug_bounds("rename-field").is_none(), "over the sheet");
    cx.simulate_keystrokes("escape");
    draw(&view, cx);
    insert(&view, cx, "ip");
    assert_eq!(typed(&view, cx).as_deref(), Some("ship"));
}
