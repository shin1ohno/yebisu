//! Importing a desktop theme on the Theme page, as a person does it.
use crate::{app::Smoke, settings::SettingsHost, settings_pages::Page, theme_picker::Palette};
use gpui::{ClipboardItem, Entity, TestAppContext, VisualTestContext, px, size};
use std::{
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

/// A desktop theme file, themes/nord.json, with keys this app does not use.
const NORD: &str = r##"{
  "name": "Nord", "type": "dark", "font_size": 13,
  "background": "#2e3440", "foreground": "#d8dee9", "selection": "#434c5e",
  "ansi": ["#3b4252", "#bf616a", "#a3be8c", "#ebcb8b", "#81a1c1", "#b48ead", "#88c0d0",
    "#e5e9f0", "#4c566a", "#bf616b", "#a3be8d", "#ebcb8c", "#81a1c2", "#b48eae", "#8fbcbb",
    "#eceff4"]
}"##;

fn saved(view: &Entity<Smoke>, cx: &mut VisualTestContext) {
    cx.run_until_parked();
    let until = Instant::now() + Duration::from_secs(5);
    while !view.update(cx, |this, cx| {
        this.poll_settings(cx);
        cx.notify();
        this.settings.as_ref().is_some_and(SettingsHost::ready)
    }) {
        assert!(Instant::now() < until, "settings did not settle");
        std::thread::sleep(Duration::from_millis(2));
    }
    cx.run_until_parked();
}

fn open<'a>(cx: &'a mut TestAppContext, root: &Path) -> (Entity<Smoke>, &'a mut VisualTestContext) {
    let host = SettingsHost::open(root.to_path_buf()).unwrap_or_else(|e| panic!("{e}"));
    let (view, cx) = cx.add_window_view(|_, cx| Smoke::new(cx));
    cx.simulate_resize(size(px(1376.), px(1032.)));
    cx.update(|window, cx| {
        view.update(cx, |this, cx| {
            this.settings = Some(host);
            this.settings_page = Page::Appearance;
            this.begin_settings_modal(window, cx);
        });
    });
    saved(&view, cx);
    (view, cx)
}

fn press(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx
        .debug_bounds(selector)
        .unwrap_or_else(|| panic!("{selector} is not drawn"))
        .center();
    cx.simulate_click(at, Default::default());
    cx.run_until_parked();
}

fn import(cx: &mut VisualTestContext, text: &str) {
    cx.write_to_clipboard(ClipboardItem::new_string(text.to_owned()));
    press(cx, "theme-import");
}

/// The background, the second ANSI colour and the selection the terminal gets.
fn colors(view: &Entity<Smoke>, cx: &mut VisualTestContext) -> [u32; 3] {
    let theme = view.read_with(cx, |this, _| this.terminal_theme());
    [
        theme.background,
        theme.palette[1],
        theme.terminal_selection(),
    ]
}

const NORD_COLORS: [u32; 3] = [0x2e3440, 0xbf616a, 0x434c5e];

#[gpui::test]
fn issue_1100_a_desktop_theme_is_imported_and_overridden_on_this_device(cx: &mut TestAppContext) {
    let root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../target/settings-tests")
        .join(format!("theme-import-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    let (view, cx) = open(cx, &root);
    assert!(cx.debug_bounds("imported").is_none(), "no empty row");

    import(cx, NORD);
    assert_eq!(colors(&view, cx), NORD_COLORS);
    assert!(cx.debug_bounds("imported-mark").is_some());

    // This device's override, and back.
    press(cx, "high-contrast");
    assert_eq!(colors(&view, cx)[0], 0x000000);
    assert!(cx.debug_bounds("imported").is_some(), "still offered");
    saved(&view, cx);
    let host = SettingsHost::open(root.clone()).unwrap_or_else(|e| panic!("{e}"));
    view.update(cx, |this, _| {
        this.look = Default::default();
        this.local_theme = Palette::default();
        this.settings = Some(host);
    });
    saved(&view, cx);
    assert_eq!(colors(&view, cx)[0], 0x000000, "the override is saved");
    press(cx, "imported");
    assert_eq!(colors(&view, cx), NORD_COLORS);

    // A file that is wrong changes nothing and says where.
    import(cx, &NORD.replace("#2e3440", "red"));
    assert_eq!(colors(&view, cx), NORD_COLORS);
    assert!(cx.debug_bounds("theme-import-failure").is_some());
    let failure = view.read_with(cx, |this, _| this.theme_import.failure.clone());
    let failure = failure.unwrap_or_else(|| panic!("no reason shown"));
    assert!(failure.contains("\"background\""), "{failure}");
    saved(&view, cx);
    let settled = view.read_with(cx, |this, _| (this.local_theme, this.look.imported.clone()));
    assert_eq!(settled.0, Palette::Imported);
    assert!(settled.1.is_some_and(|theme| theme.name == "Nord"));

    // A good one takes its place, and the reason goes.
    import(
        cx,
        r##"{"name": "Paper", "background": "#fafafa", "foreground": "#101010"}"##,
    );
    assert_eq!(colors(&view, cx)[0], 0xfafafa);
    assert!(cx.debug_bounds("theme-import-failure").is_none());
    drop(view);
    let _ = std::fs::remove_dir_all(root);
}
