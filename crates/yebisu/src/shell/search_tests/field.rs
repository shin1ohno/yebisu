//! The panel's field as a place to type: once, there, and nowhere else.
use super::*;

/// Hardware keys, the software keyboard, a composition and Command-V all
/// arrive in the field; app shortcuts and the terminal see none of it.
#[gpui::test]
fn every_way_to_type_reaches_the_field_once(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    let sidebar = view.read_with(cx, |this, _| this.sidebar_user_mode());
    cx.write_to_clipboard(gpui::ClipboardItem::new_string("d\n".into()));
    cx.simulate_keystrokes("a");
    type_text(&view, cx, "b");
    mark_text(&view, cx, "か");
    type_text(&view, cx, "蚊");
    let keys = "cmd-v backspace cmd-v cmd-b cmd-f tab up";
    crate::input_port::tests::support::press_keys(&view, cx, keys);
    assert_eq!(filter(&view, cx), "ab蚊d");
    view.read_with(cx, |this, _| {
        assert_eq!(this.sidebar_user_mode(), sidebar);
        assert!(this.find.is_none() && this.search_open());
    });
    assert_eq!(sent(&view, &receipts, cx), [""; 0]);
}

/// Settings over the panel takes the keys and gives them back with the text.
#[gpui::test]
fn settings_over_the_panel_hands_the_field_back(cx: &mut TestAppContext) {
    let (view, receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "rep");
    cx.simulate_keystrokes("cmd-,");
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |this, _| this.settings_modal),
        "fixture: Settings is open"
    );
    cx.simulate_keystrokes("q escape");
    cx.run_until_parked();
    type_text(&view, cx, "o");
    assert_eq!(filter(&view, cx), "repo");
    assert!(is_open(&view, cx));
    assert_eq!(sent(&view, &receipts, cx), [""; 0]);
}

/// A tap puts the caret where the text is drawn.
#[gpui::test]
fn a_tap_places_the_caret(cx: &mut TestAppContext) {
    let (view, _receipts, cx) = terminal(cx);
    opened(&view, cx);
    type_text(&view, cx, "repository");
    let drawn = cx
        .debug_bounds("search-field")
        .unwrap_or_else(|| panic!("the field is not painted"));
    let fourth = view.update_in(cx, |this, window, cx| {
        this.bounds_for_range(4..4, drawn, window, cx)
            .unwrap_or_else(|| panic!("no caret bounds"))
    });
    assert!(drawn.contains(&fourth.origin));
    cx.simulate_click(
        point(fourth.origin.x + px(1.), drawn.center().y),
        Modifiers::none(),
    );
    type_text(&view, cx, "-");
    assert_eq!(filter(&view, cx), "repo-sitory");
    assert!(is_open(&view, cx), "a tap in the field closed the panel");
}
