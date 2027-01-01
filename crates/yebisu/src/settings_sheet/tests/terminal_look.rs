//! The Display page sets each look of a terminal and saves it.
use crate::{
    app::Smoke,
    settings::{SettingsHost, terminal_look::CursorStyle},
};
use gpui::{Entity, TestAppContext, VisualTestContext, point, px, size};
use std::time::{Duration, Instant};

/// The page is longer than the sheet: scrolls to the control, then presses it.
fn reach(view: &Entity<Smoke>, cx: &mut VisualTestContext, selector: &'static str) {
    for step in 0..40 {
        let sheet = view.update(cx, |this, cx| {
            let content = this.shell.indicators.settings_content.handle();
            content.set_offset(point(px(0.), px(-100. * step as f32)));
            cx.notify();
            content.bounds()
        });
        cx.run_until_parked();
        let shown = cx.debug_bounds(selector);
        if shown.is_some_and(|shown| sheet.contains(&shown.center())) {
            return press(cx, selector);
        }
    }
    panic!("{selector} cannot be reached");
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let bounds = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("missing {selector}"));
    cx.simulate_click(bounds.center(), Default::default());
    cx.run_until_parked();
}

#[gpui::test]
fn display_page_sets_how_terminals_look(cx: &mut TestAppContext) {
    let root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join(format!("../../target/terminal-look-{}", std::process::id()));
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|error| panic!("{error}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = Some(host);
            this.settings_fonts = ["Menlo", "Hiragino Sans", "Zapfino"]
                .map(str::to_owned)
                .to_vec();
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
    press(cx, "settings-page-fonts");
    assert!(
        cx.debug_bounds("settings-cjk-font-2").is_none(),
        "Automatic and the one family with CJK text"
    );
    for selector in [
        "settings-cjk-font-1",
        "settings-line-height-tighter",
        "settings-line-height-tighter",
        "settings-cursor-Bar",
        "settings-cursor-blink-1",
        "settings-terminal-text-1",
    ] {
        reach(&view, cx, selector);
    }
    settle(cx);
    view.read_with(cx, |this, _| {
        assert_eq!(this.terminal.font.cjk.as_deref(), Some("Hiragino Sans"));
        assert_eq!(this.terminal.font.line_height, 0.9);
        assert_eq!(this.terminal_look.cursor, CursorStyle::Bar);
        assert!(this.terminal_look.cursor_blink && this.terminal_look.text_hidden);
    });
    let bytes =
        std::fs::read(root.join("yebisu-settings.json")).unwrap_or_else(|error| panic!("{error}"));
    let stored: serde_json::Value =
        serde_json::from_slice(&bytes).unwrap_or_else(|error| panic!("{error}"));
    for (key, value) in [
        ("terminal_cjk_font_family", "Hiragino Sans"),
        ("cursor_style", "bar"),
        ("cursor_blink", "blinking"),
        ("terminal_text", "hidden"),
    ] {
        assert_eq!(stored[key], value, "{key}");
    }
    assert_eq!(stored["terminal_line_height"], 0.9);
    reach(&view, cx, "settings-cjk-font-0");
    view.read_with(cx, |this, _| assert_eq!(this.terminal.font.cjk, None));
    drop(view);
    std::fs::remove_dir_all(root).unwrap_or_else(|error| panic!("{error}"));
}
