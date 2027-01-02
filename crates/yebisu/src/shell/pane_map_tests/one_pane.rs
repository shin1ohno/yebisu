//! The place of a map that is only a picture: with one pane the tap belongs
//! to the tab or the switcher it is drawn on, as before there were maps.
use super::sheet_tests::{draw, tap};
use super::*;
use crate::shell::rename::tests::{double_click, herdr2::documented, install_fake};
use crate::shell::rename::{FieldDismiss, FieldEvent, FieldRestored};
use gpui::{Entity, TouchEvent, TouchId, TouchPhase, VisualTestContext};

const MAP: &str = "shell-tab-map-0";

/// Two taps of a finger, at `first` and at `second`.
fn taps(
    cx: &mut VisualTestContext,
    first: gpui::Point<gpui::Pixels>,
    then: gpui::Point<gpui::Pixels>,
) {
    for (id, at) in [(3, first), (4, then)] {
        for phase in [TouchPhase::Started, TouchPhase::Ended] {
            cx.simulate_event(TouchEvent {
                id: TouchId(id),
                phase,
                position: at,
                predicted_position: None,
                force: None,
            });
        }
        cx.run_until_parked();
    }
}

fn map_open(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |this, _| this.pane_map_open())
}

fn panes(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> usize {
    view.read_with(cx, |this, _| {
        this.tab_maps()
            .first()
            .map_or(0, yebisu_parity::map::TabMap::panes)
    })
}

#[gpui::test]
fn start_4_one_pane_in_a_narrow_window_opens_the_tab_list(cx: &mut TestAppContext) {
    let (view, _host, cx, _root) = documented(cx);
    cx.simulate_resize(size(px(340.), px(844.)));
    draw(&view, cx);
    assert_eq!(panes(&view, cx), 1);
    tap(cx, "shell-compact-map");
    assert!(!map_open(&view, cx), "the map of one pane is a picture");
    draw(&view, cx);
    let list = cx.debug_bounds("shell-compact-tabs");
    assert!(list.is_some(), "the switcher took the tap");
}

#[gpui::test]
fn start_4_one_pane_leaves_the_tap_to_the_tab(cx: &mut TestAppContext) {
    let (view, _host, cx, _root) = documented(cx);
    let field = install_fake(&view, cx);
    draw(&view, cx);
    tap(cx, MAP);
    assert!(!map_open(&view, cx), "the map of one pane is a picture");
    assert_eq!(field.presents(), 0, "one tap renames nothing");
    std::thread::sleep(std::time::Duration::from_millis(700));
    double_click(cx, MAP);
    draw(&view, cx);
    assert_eq!(field.presents(), 1, "a double tap there renames");
}

/// With two panes one tap on the map opens it. A double tap renames wherever
/// on the tab its taps are, with a finger and with a mouse.
#[gpui::test]
fn start_4_a_double_tap_renames_wherever_it_is_made(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    let field = install_fake(&view, cx);
    draw(&view, cx);
    assert!(panes(&view, cx) > 1);
    let map = cx.debug_bounds(MAP).unwrap_or_else(|| panic!("the map"));
    let name = gpui::point(map.right() + px(6.), map.center().y);
    let map = gpui::point(map.right() - px(4.), map.center().y);
    for (times, (first, second)) in [(map, map), (map, name), (name, map), (name, name)]
        .into_iter()
        .enumerate()
    {
        taps(cx, first, second);
        draw(&view, cx);
        assert!(!map_open(&view, cx), "{first:?} {second:?}");
        assert_eq!(field.presents(), times + 1, "{first:?} {second:?}");
        field.push(FieldEvent::Dismissed(FieldDismiss::Escape));
        field.push(FieldEvent::InputRestored(FieldRestored::Text));
        draw(&view, cx);
        std::thread::sleep(std::time::Duration::from_millis(700));
    }
    tap(cx, MAP);
    assert!(map_open(&view, cx), "one tap opens the map of two panes");
}
