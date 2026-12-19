//! SH1-758: the bar as a touch range's edit menu goes where iPadOS puts its
//! edit menu (`shell/edit_bar_place.rs`): centred over the range, above it
//! when there is room, else below it, kept inside the terminal.
use crate::shell::edit_bar::{
    EDIT_BAR_HEIGHT, EditBarItem, edit_bar_items,
    place::{CANVAS_MARGIN, SELECTION_GAP, bar_origin, bar_size},
};
use gpui::{Bounds, Pixels, point, px, size};

/// A terminal drawn at (100, 50), 800 by 600.
fn canvas() -> Bounds<Pixels> {
    Bounds::new(point(px(100.), px(50.)), size(px(800.), px(600.)))
}

/// A range drawn from (`x`, `y`), `width` by one 20 pt row.
fn range(x: f32, y: f32, width: f32) -> Bounds<Pixels> {
    Bounds::new(point(px(x), px(y)), size(px(width), px(20.)))
}

const BAR: (f32, f32) = (400., EDIT_BAR_HEIGHT);

#[test]
fn the_bar_goes_above_the_range_centred_over_it() {
    let (x, y) = bar_origin(range(400., 300., 60.), canvas(), BAR);
    assert_eq!(x, 430. - 200., "centred over the range");
    assert_eq!(y, 300. - SELECTION_GAP - EDIT_BAR_HEIGHT, "above it");
}

#[test]
fn a_range_too_near_the_top_gets_the_bar_below_it() {
    let (_, y) = bar_origin(range(400., 80., 60.), canvas(), BAR);
    assert_eq!(y, 100. + SELECTION_GAP, "below it");
}

#[test]
fn a_range_with_no_room_on_either_side_gets_the_bar_at_the_top() {
    let tall = Bounds::new(point(px(400.), px(60.)), size(px(60.), px(580.)));
    let (_, y) = bar_origin(tall, canvas(), BAR);
    assert_eq!(
        y,
        50. + CANVAS_MARGIN,
        "inside the terminal, over the range"
    );
}

#[test]
fn the_bar_stays_inside_the_terminal_sideways() {
    let left = bar_origin(range(102., 300., 16.), canvas(), BAR);
    assert_eq!(left.0, 100. + CANVAS_MARGIN, "the left edge");
    let right = bar_origin(range(880., 300., 16.), canvas(), BAR);
    assert_eq!(right.0, 900. - CANVAS_MARGIN - 400., "the right edge");
    let wide = bar_origin(range(400., 300., 60.), canvas(), (900., EDIT_BAR_HEIGHT));
    assert_eq!(wide.0, 100. + CANVAS_MARGIN, "wider than the terminal");
}

#[test]
fn the_bar_size_is_its_buttons_and_rules_within_the_terminal() {
    let items = edit_bar_items(true);
    assert_eq!(items.len(), 5);
    let (wide, height) = bar_size(&items, 1000.);
    assert_eq!(height, EDIT_BAR_HEIGHT);
    // Copy 64, Copy as One Line 140, Paste 68, Paste image 112, Cancel 44,
    // and a 1 pt rule between each two.
    assert_eq!(wide, 432.);
    let (narrow, _) = bar_size(&items, 300.);
    assert_eq!(narrow, 300. - CANVAS_MARGIN * 2.);
    assert_eq!(bar_size(&[EditBarItem::Cancel], 1000.).0, EDIT_BAR_HEIGHT);
}
