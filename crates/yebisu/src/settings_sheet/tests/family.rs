use super::*;
use gpui::{Modifiers, Point, TestAppContext, VisualTestContext};

#[path = "support.rs"]
pub(in crate::settings_sheet::view) mod support;
use support::{Sheet, bounds, open, press};

/// The chooser as an iPad with 40 fixed-pitch families would show it.
fn chooser(cx: &mut TestAppContext, height: f32) -> (Sheet, &mut VisualTestContext) {
    open(cx, "family", size(px(1200.), px(height)), |this| {
        this.settings_family.shown = true;
        let mut names = vec![TERMINAL_FAMILY.to_owned()];
        names.extend((1..40).map(|n| format!("Test Mono {n:02}")));
        this.settings_fonts = names;
    })
}

fn is_open(sheet: &Sheet, cx: &mut VisualTestContext) -> bool {
    sheet
        .view
        .read_with(cx, |this, _| this.settings_family.is_open())
}

fn family(sheet: &Sheet, cx: &mut VisualTestContext) -> String {
    sheet
        .view
        .read_with(cx, |this, _| this.terminal.font.family.clone())
}

fn page(
    sheet: &Sheet,
    cx: &mut VisualTestContext,
) -> (Bounds<Pixels>, Bounds<Pixels>, Point<Pixels>) {
    let offset = sheet.view.read_with(cx, |this, _| {
        this.shell.indicators.settings_content.handle().offset()
    });
    (
        bounds(cx, "font-plus"),
        bounds(cx, "settings-board"),
        offset,
    )
}

#[gpui::test]
fn issue_82_the_font_list_opens_over_the_page_and_moves_nothing(cx: &mut TestAppContext) {
    let (sheet, cx) = chooser(cx, 800.);
    let before = page(&sheet, cx);
    press(cx, "settings-family");
    assert!(is_open(&sheet, cx));
    assert_eq!(page(&sheet, cx), before, "opening the list moved the page");
    let list = bounds(cx, "settings-family-list");
    assert!(list.left() >= px(0.) && list.top() >= px(0.));
    assert!(list.right() <= px(1200.) && list.bottom() <= px(800.));
    assert!(list.size.height >= px(200.), "{list:?} shows no list");
    let button = bounds(cx, "settings-family");
    assert_eq!(list.left(), button.left());
    assert!(
        list.top() >= button.bottom() || list.bottom() <= button.top(),
        "{list:?} covers {button:?}"
    );

    cx.simulate_keystrokes("down down");
    cx.run_until_parked();
    assert_eq!(page(&sheet, cx), before, "the arrows moved the page");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!is_open(&sheet, cx));
    assert_eq!(family(&sheet, cx), "Test Mono 02");
    assert_eq!(sheet.file(cx)["terminal_font_family"], "Test Mono 02");
}

#[gpui::test]
fn issue_82_arrows_keep_the_highlighted_font_in_sight(cx: &mut TestAppContext) {
    let (sheet, cx) = chooser(cx, 800.);
    press(cx, "settings-family");
    for _ in 0..50 {
        cx.simulate_keystrokes("down");
    }
    cx.run_until_parked();
    let list = bounds(cx, "settings-family-list");
    let last = bounds(cx, "settings-family-39");
    assert!(last.top() >= list.top() && last.bottom() <= list.bottom());
    cx.simulate_keystrokes("up enter");
    cx.run_until_parked();
    assert_eq!(family(&sheet, cx), "Test Mono 38");
    // The list opens again at the chosen font.
    press(cx, "settings-family");
    let list = bounds(cx, "settings-family-list");
    let chosen = bounds(cx, "settings-family-38");
    assert!(chosen.top() >= list.top() && chosen.bottom() <= list.bottom());
}

#[gpui::test]
fn issue_82_a_tap_chooses_and_escape_or_a_tap_outside_only_closes_the_list(
    cx: &mut TestAppContext,
) {
    let (sheet, cx) = chooser(cx, 800.);
    let modal =
        |cx: &mut VisualTestContext| sheet.view.read_with(cx, |this, _| this.settings_modal);
    press(cx, "settings-family");
    press(cx, "settings-family");
    assert!(!is_open(&sheet, cx), "the row's own button closes the list");
    press(cx, "settings-family");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!is_open(&sheet, cx) && modal(cx));
    press(cx, "settings-family");
    let title = bounds(cx, "settings-title").center();
    cx.simulate_click(title, Modifiers::default());
    cx.run_until_parked();
    assert!(!is_open(&sheet, cx) && modal(cx));
    assert_eq!(family(&sheet, cx), TERMINAL_FAMILY);
    press(cx, "settings-family");
    press(cx, "settings-family-3");
    assert!(!is_open(&sheet, cx));
    assert_eq!(family(&sheet, cx), "Test Mono 03");
    // Closed with the list open, the sheet opens again without it.
    press(cx, "settings-family");
    press(cx, "settings-close");
    assert!(!is_open(&sheet, cx) && !modal(cx));
}

#[gpui::test]
fn issue_82_the_list_stays_inside_a_low_window(cx: &mut TestAppContext) {
    let (sheet, cx) = chooser(cx, 800.);
    // The second window is lower than the whole list.
    for height in [420., 250.] {
        cx.simulate_resize(size(px(1200.), px(height)));
        cx.run_until_parked();
        // The row may be below the fold there; the list is still in the window.
        sheet
            .view
            .update(cx, |this, cx| this.toggle_family_list(cx));
        cx.run_until_parked();
        let list = bounds(cx, "settings-family-list");
        assert!(
            list.top() >= px(0.) && list.bottom() <= px(height),
            "{height}: {list:?}"
        );
        assert!(list.size.height >= px(metric::TOUCH), "{height}: {list:?}");
        sheet
            .view
            .update(cx, |this, cx| this.toggle_family_list(cx));
    }
}

#[gpui::test]
fn the_chooser_is_off_until_an_ipad_proved_an_installed_font(cx: &mut TestAppContext) {
    let (_sheet, cx) = open(cx, "family-off", size(px(1200.), px(800.)), |_| ());
    assert!(cx.debug_bounds("settings-board").is_some());
    assert!(cx.debug_bounds("settings-family").is_none());
}

#[test]
fn only_fixed_pitch_families_are_offered() {
    let fonts = super::super::terminal_font::tests::text_system();
    let text = TextSystem::new(fonts);
    let names = ["Wide Sans", "Test Mono", "Test Mono", "bad\nname"].map(str::to_owned);
    assert_eq!(
        offered(&text, names.to_vec(), true),
        [TERMINAL_FAMILY, "Test Mono"]
    );
    // With the chooser off no family is loaded, as before.
    assert_eq!(
        offered(&text, names.to_vec(), false),
        ["Test Mono", "Wide Sans"]
    );
}
