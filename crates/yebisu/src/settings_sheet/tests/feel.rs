//! The Input page sets how terminals answer a scroll, a key and a tap, and the
//! Sidebar page how the sidebar opens and marks its working agents.
use crate::{app::Smoke, settings::SettingsHost};
use gpui::{TestAppContext, VisualTestContext, px, size};
use std::time::{Duration, Instant};

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn input_page_sets_the_scroll_speed_and_the_tap(cx: &mut TestAppContext) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/terminal-feel-{}", std::process::id()));
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = Some(host);
            this.begin_settings_modal(window, cx);
        })
    });
    let settle = |cx: &mut VisualTestContext| {
        let until = Instant::now() + Duration::from_secs(5);
        while !view.update(cx, |this, cx| {
            this.poll_settings(cx);
            this.settings.as_ref().is_some_and(SettingsHost::ready)
        }) {
            assert!(Instant::now() < until, "settings did not settle");
            std::thread::sleep(Duration::from_millis(2));
        }
        cx.run_until_parked();
    };
    settle(cx);
    press(cx, "settings-page-input");
    view.update(cx, |this, cx| {
        // The page is longer than the sheet.
        let content = &this.shell.indicators.settings_content;
        content.handle().scroll_to_bottom();
        cx.notify();
    });
    cx.run_until_parked();
    let before = view.read_with(cx, |this, _| this.settings_values());
    press(cx, "settings-scroll-speed-50");
    press(cx, "settings-page-keys-1");
    press(cx, "settings-terminal-tap-1");
    settle(cx);
    let mut expected = before;
    expected.feel.tap_hides_keyboard = true;
    expected.feel.page_keys_scroll = true;
    expected.feel.scroll_speed = crate::settings::feel::ScrollSpeed::OFFERED[0].0;
    view.read_with(cx, |this, _| assert_eq!(this.settings_values(), expected));
    let bytes =
        std::fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|error| panic!("{error}"));
    let stored: serde_json::Value =
        serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(stored["terminal_scroll_speed"], 0.5);
    assert_eq!(stored["page_keys"], "scroll");
    assert_eq!(stored["terminal_tap"], "hide-keyboard");
    press(cx, "settings-page-sidebar");
    press(cx, "settings-open-sidebar-1");
    press(cx, "settings-working-agents-1");
    settle(cx);
    expected.sidebar_look.opens_over = true;
    expected.sidebar_look.working_turns = true;
    view.read_with(cx, |this, _| assert_eq!(this.settings_values(), expected));
    let bytes =
        std::fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|error| panic!("{error}"));
    let stored: serde_json::Value =
        serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(stored["open_sidebar"], "over");
    assert_eq!(stored["working_agents"], "turning");
    drop(view);
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}
