//! Themes in the palette's search (herdr-app #1093).
use crate::{settings::SettingsHost, theme::Theme, theme_picker::SUPPORTED};
use gpui::TestAppContext;
use std::time::{Duration, Instant};

/// Every theme that the search lists applies when it is run, stays, and is
/// saved; none is listed while it could not be.
#[gpui::test]
fn issue_1093_every_listed_theme_applies(cx: &mut TestAppContext) {
    let (view, cx, _wire) = super::support::connected(cx, false);
    let rows = ["palette-theme-owner-default", "palette-theme-high-contrast"];
    assert_eq!(rows.len(), SUPPORTED.len(), "a new theme needs a row here");
    // What UIKit does once the palette's field is gone.
    let closed = |cx: &mut gpui::VisualTestContext| {
        view.update(cx, |this, _| this.controlled_text_retirement());
        for _ in 0..3 {
            view.update(cx, |this, cx| {
                this.poll_terminal(cx);
                cx.notify();
            });
            cx.run_until_parked();
        }
    };
    let search = |cx: &mut gpui::VisualTestContext| {
        cx.simulate_keystrokes("cmd-shift-p");
        cx.run_until_parked();
        cx.simulate_input("theme");
        cx.run_until_parked();
    };
    search(cx);
    for row in rows {
        assert_eq!(cx.debug_bounds(row), None, "no settings to keep it in");
    }
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    closed(cx);

    let root = std::env::temp_dir().join(format!("yebisu-palette-themes-{}", std::process::id()));
    view.update(cx, |this, _| {
        let settings = SettingsHost::open(root.clone());
        this.settings = Some(settings.unwrap_or_else(|e| panic!("settings: {e}")));
    });
    // The second by the keyboard: the last row, then back to the first.
    for (row, palette, keys) in [
        (rows[1], SUPPORTED[1], "up enter"),
        (rows[0], SUPPORTED[0], "enter"),
    ] {
        search(cx);
        for row in rows {
            assert!(cx.debug_bounds(row).is_some(), "{row}");
        }
        cx.simulate_keystrokes(keys);
        cx.run_until_parked();
        assert_eq!(cx.debug_bounds("action-palette"), None, "{row}: it closes");
        closed(cx);
        let wanted = Theme::from_palette(palette).background;
        let deadline = Instant::now() + Duration::from_secs(5);
        while !view.update(cx, |this, cx| {
            this.poll_settings(cx);
            this.settings.as_ref().is_some_and(SettingsHost::ready)
        }) {
            assert!(Instant::now() < deadline, "settings are not loaded");
            std::thread::sleep(Duration::from_millis(2));
        }
        view.read_with(cx, |this, _| {
            assert_eq!(Theme::from_palette(this.local_theme).background, wanted);
            let kept = this.settings.as_ref().map(|settings| settings.draft.theme);
            assert_eq!(kept, Some(palette));
        });
    }
    view.update(cx, |this, _| this.settings = None);
    let _ = std::fs::remove_dir_all(root);
}
