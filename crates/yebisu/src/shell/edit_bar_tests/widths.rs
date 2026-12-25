//! The bar at every width beside the bar of 2c5fd08, before Quote came: a
//! button that stood on it at a width still stands there.
use super::quote::showing;
use crate::{
    handoff_view::touch_selection_fixture::ready,
    settings::look::InterfaceText,
    shell::edit_bar::{EditBarItem, edit_bar_fit, fit, quote::items},
};
use gpui::{TestAppContext, px, size};

/// `edit_bar_fit` of 2c5fd08 (its shell/edit_bar.rs): the design's widths
/// 64, 140, 68, 112 and 44, four rules and two margins of 10, whatever the
/// text; under their sum only Paste image left.
fn before(width: f32) -> Vec<EditBarItem> {
    use EditBarItem::{Cancel, Copy, CopyOneLine, Paste, PasteImage};
    let mut buttons = vec![Copy, CopyOneLine, Paste, PasteImage, Cancel];
    if width < 452. {
        buttons.retain(|button| *button != PasteImage);
    }
    buttons
}

#[test]
fn every_width_keeps_the_buttons_it_had() {
    for width in 0..1200 {
        let width = width as f32;
        assert_eq!(edit_bar_fit(true, width).shown, before(width), "{width}");
        let with_quote = fit(items(true, true), width, EditBarItem::width);
        let others: Vec<_> = with_quote
            .shown
            .iter()
            .filter(|button| **button != EditBarItem::Quote)
            .copied()
            .collect();
        assert_eq!(others, before(width), "{width} with Quote");
    }
}

/// The bar as the window draws it, with the design's text and the largest.
#[gpui::test]
fn every_drawn_bar_keeps_the_buttons_it_had(cx: &mut TestAppContext) {
    let (view, cx, _wire) = showing(cx, "bar-widths", &[(5, "done")]);
    let buttons = [
        (EditBarItem::Copy, "edit-bar-copy"),
        (EditBarItem::CopyOneLine, "edit-bar-copy-one-line"),
        (EditBarItem::Paste, "edit-bar-paste"),
        (EditBarItem::PasteImage, "edit-bar-paste-image"),
        (EditBarItem::Cancel, "edit-bar-cancel"),
    ];
    for points in [None, Some(18.)] {
        view.update(cx, |this, cx| {
            this.look.interface_text = points
                .and_then(InterfaceText::from_points)
                .unwrap_or_default();
            cx.notify();
        });
        let mut at_the_edge = 0;
        for width in (340..1000).step_by(4) {
            cx.simulate_resize(size(px(width as f32), px(1000.)));
            cx.run_until_parked();
            ready(&view, cx);
            view.update(cx, |this, cx| this.select_shown(cx));
            cx.run_until_parked();
            let given = view.read_with(cx, |this, _| this.shell.edit_bar.available_width);
            let given = given.unwrap_or_else(|| panic!("{width}: the bar has no width"));
            let bar = cx.debug_bounds("edit-bar");
            let bar = bar.unwrap_or_else(|| panic!("{width}: no bar"));
            let had = before(given);
            for (button, id) in buttons {
                if !had.contains(&button) {
                    continue;
                }
                let at = cx.debug_bounds(id);
                let at = at.unwrap_or_else(|| panic!("{points:?} {width} ({given}): no {id}"));
                // The others can be scrolled to, as in a narrow bar before.
                assert!(
                    button != EditBarItem::Cancel || at.right() <= bar.right(),
                    "{points:?} {width} ({given}): Cancel is out of the bar"
                );
                // With the design's text every one is in view at once.
                assert!(
                    points.is_some() || given < 452. || at.right() <= bar.right(),
                    "{width} ({given}): {id} is out of the bar"
                );
            }
            at_the_edge += usize::from((452.0..528.).contains(&given));
        }
        assert!(at_the_edge > 5, "{points:?}: {at_the_edge} middle widths");
    }
}
